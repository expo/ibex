//! Regular expression calls made straight from compiled code. Nothing here collects, calls guest
//! code or writes before the result is final, so the caller keeps its registers in C locals. Every
//! doubt declines and the ordinary call runs.
//!
//! @ref LLP 0024#13-direct-regular-expression-calls-2026-12-19 — direct calls and unread results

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
    let Some((hooks, _, direct)) = vm.regexp_trial else { return 0 };
    if vm.profiler.is_some() || !vm.subsystems.regexp.is_some_and(|active| core::ptr::eq(active, hooks)) {
        return 0;
    }
    let Some(value) = direct(vm, bid, Value(this), [a0, a1], unused != 0) else { return 0 };
    // As the slow call counts it. Matching creates no atoms, shapes or symbols, so nothing needs a sync.
    vm.slow_stats.record_native_call(bid);
    unsafe { *out = value.raw() };
    1
}

/// The subsystem hook: only programs that use regular expressions link the matcher.
pub(crate) fn direct(vm: &mut Vm, bid: u32, this: Value, [a0, a1]: [Value; 2], unused: bool) -> Option<Value> {
    if vm.available_fuel() != u64::MAX || !vm.can_nursery_bump() || vm.deadline.is_some() || vm.interrupt_handle().is_some() {
        return None;
    }
    if bid == BuiltinId::StringReplace as u32 {
        try_replace(vm, this, a0, a1, unused)
    } else if bid == BuiltinId::RegExpTest as u32 {
        crate::regexp_es2024::refresh_regexp_proto_clean_epoch(vm).then(|| try_match(vm, this, a0, false))?
    } else if unused {
        try_match(vm, this, a0, true)
    } else {
        crate::regexp_es2024::try_exec(vm, this, a0, false)
    }
}

/// Whether `re` matches short one-byte text, with the `lastIndex` of `exec`. `exec` also pays for
/// the exact end of the match, which `test` may not need.
fn try_match(vm: &mut Vm, rx: Value, text: Value, exec: bool) -> Option<Value> {
    if !text.is_string() || !crate::regexp_js::is_regexp(vm, rx) {
        return None;
    }
    let re = vm.heap.ptr_to_raw(rx.as_ptr()?) as *mut RegExpCell;
    let (id, flags, last, plain) = unsafe {
        ((*re).header.extra, (*re).flags, (*re).last_index,
            (*re).props.is_null() && (*re).proto == vm.roots.intrinsics.regexp_proto && !(*re).header.is_frozen_cell())
    };
    let (bytes, wide, _, _) = unsafe { string_parts(&vm.heap, text.as_ptr()?) };
    if !plain || wide || bytes.len() > TRIAL_STEPS {
        return None;
    }
    let update = flags & (FLAG_G | FLAG_Y) != 0;
    let start = if update { last.as_smi()?.max(0) as usize } else { last.as_smi().map(|_| 0)? };
    let scratch = vm.regexp_scratch.get_or_insert_default();
    let (end, cost) = vm.regexps.get(id)?
        .end_at_budgeted_with_scratch(RegExpInput::Latin1(bytes), start, TRIAL_STEPS, scratch, exec);
    let end = end.ok()?;
    let _ = vm.charge_runtime_fuel(cost as u64);
    if update {
        unsafe { (*re).last_index = SmallValue::from_smi(end.unwrap_or(0) as i32)? };
    }
    Some(Value::from_bool(end.is_some()))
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
    // No template byte adds more than the text. A result that surely fits the free nursery could
    // not have failed to allocate, so skipping it hides no error.
    let most = flat.len().saturating_mul(rep.len()).saturating_mul(bytes.len()).saturating_add(bytes.len());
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
    vm.regexp_scratch.get_or_insert_default().flat = flat.caps;
    let _ = vm.charge_runtime_fuel(cost as u64);
    if flags & FLAG_G != 0 {
        unsafe { (*(vm.heap.ptr_to_raw(re_ptr) as *mut RegExpCell)).last_index = SmallValue::from_smi(0)? };
    }
    Some(result)
}
