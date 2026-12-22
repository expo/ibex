//! Regular expression calls made straight from compiled code. Nothing here collects, calls guest
//! code or writes before the result is final, so the caller keeps its registers in C locals. Every
//! doubt declines and the ordinary call runs.
//!
//! @ref LLP 0024#20-direct-regular-expression-calls-2026-12-19 — direct calls and unread results

use crate::abi::VmState;
use crate::builtins::BuiltinId;
use crate::regexp::{FLAG_G, FLAG_Y, RegExpInput};
use crate::regexp_es2024::TRIAL_STEPS;
use crate::slow::vm_from_state;
use crate::string::string_parts;
use crate::vm::Vm;
use ibex_heap::RegExpCell;
use ibex_value::{SmallValue, Value};

/// # Safety
/// The state belongs to this active VM, `args` holds two values and `out` is writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ibex_regexp_direct(
    state: *mut VmState,
    bid: u32,
    this: u64,
    args: *const u64,
    unused: u32,
    out: *mut u64,
) -> i32 {
    let mut vm = unsafe { vm_from_state(state) };
    let vm: &mut Vm = &mut vm;
    let (a0, a1) = unsafe { (Value(*args), Value(*args.add(1))) };
    let Some(trial) = vm.regexp_trial else { return 0 };
    let Some(value) = (trial.direct)(vm, bid, Value(this), [a0, a1], unused != 0) else { return 0 };
    // As the slow call counts it. Matching creates no atoms, shapes or symbols, so nothing needs a sync.
    vm.slow_stats.record_native_call(bid);
    unsafe { *out = value.raw() };
    1
}

/// The subsystem hook: only programs that use regular expressions link the matcher.
pub(crate) fn direct(vm: &mut Vm, bid: u32, this: Value, [a0, a1]: [Value; 2], unused: bool) -> Option<Value> {
    if vm.preempt_check.is_some() {
        return None;
    }
    crate::regexp_trial::eligible(vm)?;
    // The trials of the interpreter do the rest. They bound a result that nobody reads before they
    // skip it, so its missing allocation cannot hide an error.
    if bid == BuiltinId::RegExpExec as u32 {
        crate::regexp_es2024::try_exec(vm, this, a0, unused)
    } else if bid == BuiltinId::RegExpTest as u32 {
        crate::regexp_trial::read(vm, this, a0, true)
    } else if unused && crate::regexp_trial::discard_replace(vm, this, a0, a1).is_some() {
        Some(Value::UNDEFINED)
    } else {
        try_replace(vm, this, a0, a1, unused)
    }
}

/// `text.replace(re, "template")` on short one-byte text.
fn try_replace(vm: &mut Vm, text: Value, rx: Value, template: Value, unused: bool) -> Option<Value> {
    if !text.is_string()
        || !template.is_string()
        || !crate::regexp_es2024::is_plain_fast_regexp_replace(vm, rx)
    {
        return None;
    }
    let re_ptr = rx.as_ptr()?;
    let (id, flags) = unsafe {
        let re = &*(vm.heap.ptr_to_raw(re_ptr) as *const RegExpCell);
        (re.header.extra, re.flags)
    };
    if flags & FLAG_Y != 0 {
        return None;
    }
    let (bytes, wide, _, _) = unsafe { string_parts(&vm.heap, text.as_ptr()?) };
    let (rep, rep_wide, _, _) = unsafe { string_parts(&vm.heap, template.as_ptr()?) };
    if wide || rep_wide || bytes.len() > TRIAL_STEPS {
        return None;
    }
    let scratch = vm.regexp_scratch.get_or_insert_default();
    let compiled = vm.regexps.get(id)?;
    let (res, cost) = compiled.exec_all_flat_budgeted_with_scratch(
        RegExpInput::Latin1(bytes), flags & FLAG_G != 0, TRIAL_STEPS, scratch,
    );
    let flat = res.ok()?;
    let mut result = text;
    // A template byte adds itself or at most the text. A result that surely fits the free nursery
    // could not have failed to allocate, so skipping it hides no error.
    let most = flat.len().saturating_mul(rep.len()).saturating_mul(bytes.len().max(1)).saturating_add(bytes.len());
    let room = (vm.state.nursery_end - vm.state.nursery_ptr) as usize;
    if unused && most <= ibex_heap::LARGE_PAYLOAD_THRESHOLD - 32 && ibex_heap::string_inline_size(most) <= room {
        result = Value::UNDEFINED;
    } else if !flat.is_empty() {
        let mut out = std::mem::take(&mut scratch.text);
        out.clear();
        let mut last = 0;
        for m in 0..flat.len() {
            let (start, end) = flat.match_span(m);
            out.extend_from_slice(&bytes[last..start]);
            crate::regexp_js::expand_replacement_latin1_flat(rep, bytes, compiled, &flat, m, &mut out);
            last = end;
        }
        out.extend_from_slice(&bytes[last..]);
        // Room in the nursery keeps the allocation below from collecting.
        if out.len() > ibex_heap::LARGE_PAYLOAD_THRESHOLD - 32 || ibex_heap::string_inline_size(out.len()) > room {
            return None;
        }
        result = Value::from_string(vm.alloc_ascii_fast(&out).ok()?);
        vm.regexp_scratch.get_or_insert_default().text = out;
    }
    let _ = vm.charge_runtime_fuel(cost as u64);
    if flags & FLAG_G != 0 {
        unsafe { (*(vm.heap.ptr_to_raw(re_ptr) as *mut RegExpCell)).last_index = SmallValue::from_smi(0)? };
    }
    Some(result)
}
