//! @ref LLP 0003#2 — a paused native call restarts at the saved instruction.
//! Only retry a side-effect-free prefix with the same evaluated operands.

use crate::Vm;
use crate::builtins::BuiltinId;
use crate::collections::collections_builtins::is_intrinsic_native;
use crate::fuel::RuntimeCharge;
use crate::object_fast::{FastOwnProp, fast_own_prop_desc};
use crate::regexp::{CompiledRegExp, FLAG_G, FLAG_Y, MAX_BACKTRACK_STEPS, RegExpInput};
use crate::regexp_es2024::{TRIAL_BYTES, TRIAL_STEPS};
use crate::regexp_fast::FastMatcher;
use ibex_bc::decode::DecodedOp;
use ibex_value::{HeapPtr32, Value};

pub(super) struct ClassBudget {
    pub steps: usize,
    pub refused: bool,
}

// @ref LLP 0003#2 — one class scan has a bounded synchronous cost.
// A positive grant is required. In particular, an ordinary one-shot
// limit must never borrow from a future slice.
pub(super) fn class_budget(
    vm: &Vm,
    re: &CompiledRegExp,
    input: RegExpInput<'_>,
    single: bool,
    steps: usize,
) -> ClassBudget {
    let ordinary = ClassBudget {
        steps,
        refused: false,
    };
    let RegExpInput::Latin1(bytes) = input else {
        return ordinary;
    };
    let limit = bytes.len().div_ceil(32);
    if single
        && steps > 0
        && limit > steps
        && limit <= TRIAL_STEPS
        && stepped_outer(vm)
        && matches!(re.fast_matcher, FastMatcher::SingleClass { non_ascii_bail, .. }
            if !non_ascii_bail || bytes.is_ascii())
    {
        // @ref LLP 0037.000#227 — a strict reservation refusal still
        // pays for the inspected prefix. Do not retain it as a retry.
        let left = vm
            .nested_overdraw_cap
            .saturating_sub(vm.nested_overdraw_used);
        let refused = (limit - steps) as u64 >= left;
        ClassBudget {
            steps: if refused { steps } else { limit },
            refused,
        }
    } else {
        ordinary
    }
}

fn stepped(vm: &Vm) -> bool {
    vm.locked_down && stepped_outer(vm)
}

fn stepped_outer(vm: &Vm) -> bool {
    vm.allow_pause_active
        && vm.nested_rust_depth == 0
        && vm.runtime_charge == RuntimeCharge::Ordinary
        && vm.state.fuel_slice_granted != 0
        && !vm.overdraw_slice_active
        && vm.state.fuel_remaining_u64 != u64::MAX
        && vm.deadline.is_none()
        && vm.preempt_check.is_none()
        && vm.interrupt_handle().is_none()
}

// @ref LLP 0003#2 — a fused mutable property call has already
// observed the method. A getter may have replaced itself. Keep the
// call inside the same bounded scope as a generic symbol replacement.
#[inline]
pub(super) fn after_lookup<T>(vm: &mut Vm, call: impl FnOnce(&mut Vm) -> T) -> T {
    if !vm.locked_down
        && stepped_outer(vm)
        && matches!(
            crate::fast_paths::saved_call(vm),
            Some((
                DecodedOp::CallProp1 { .. } | DecodedOp::CallProp2 { .. },
                _,
                _
            ))
        )
    {
        vm.continue_after_effects(call)
    } else {
        call(vm)
    }
}

fn direct(vm: &Vm, receiver: Value, args: &[Value], builtin: BuiltinId) -> bool {
    let Some((op, regs, module)) = crate::fast_paths::saved_call(vm) else {
        return false;
    };
    let reg = |r: u8| regs.get(usize::from(r)).copied();
    let native = |f| reg(f).is_some_and(|value| is_intrinsic_native(vm, value, builtin));
    // A fused call also redoes property lookup. Its receiver is either
    // a primitive string or a plain RegExp without any own override.
    let fixed = |atom: u16| {
        // A getter could have replaced itself with this exact data
        // property. A mutable realm must already have saved the callee.
        if !vm.locked_down {
            return false;
        }
        let (proto, name) = match builtin {
            BuiltinId::StringReplace => (vm.roots.intrinsics.string_proto, "replace"),
            BuiltinId::StringReplaceAll => (vm.roots.intrinsics.string_proto, "replaceAll"),
            BuiltinId::StringMatch => (vm.roots.intrinsics.string_proto, "match"),
            BuiltinId::RegExpTest => (vm.roots.intrinsics.regexp_proto, "test"),
            BuiltinId::RegExpExec => (vm.roots.intrinsics.regexp_proto, "exec"),
            _ => return false,
        };
        let Some(key) = vm.roots.atoms.lookup(name) else {
            return false;
        };
        if module.mod_str_atoms.get(usize::from(atom)) != Some(&key) {
            return false;
        }
        let FastOwnProp::Data {
            val,
            writable: false,
            configurable: false,
        } = fast_own_prop_desc(vm, Value::from_object(proto), key)
        else {
            return false;
        };
        is_intrinsic_native(vm, val, builtin)
    };
    match (op, args) {
        (DecodedOp::CallProp1 { obj, atom, a0, .. }, [x]) => {
            reg(obj) == Some(receiver) && reg(a0) == Some(*x) && fixed(atom)
        }
        (
            DecodedOp::CallProp2 {
                obj, atom, a0, a1, ..
            },
            [x, y],
        ) => {
            reg(obj) == Some(receiver) && reg(a0) == Some(*x) && reg(a1) == Some(*y) && fixed(atom)
        }
        (
            DecodedOp::CallThis1 {
                callee, this_r, a0, ..
            },
            [x],
        ) => reg(this_r) == Some(receiver) && reg(a0) == Some(*x) && native(callee),
        (
            DecodedOp::CallThis2 {
                callee,
                this_r,
                a0,
                a1,
                ..
            },
            [x, y],
        ) => {
            reg(this_r) == Some(receiver)
                && reg(a0) == Some(*x)
                && reg(a1) == Some(*y)
                && native(callee)
        }
        (DecodedOp::Call { base, argc, .. }, _) => {
            let i = usize::from(base);
            usize::from(argc) == args.len()
                && native(base)
                && regs.get(i + 1) == Some(&receiver)
                && regs.get(i + 2..i + 2 + args.len()) == Some(args)
        }
        _ => false,
    }
}

// A single scalar charge, never a root. A moving collection invalidates
// the key. Rechecking the invocation is required even for a cache hit.
#[derive(Clone, Copy)]
pub(super) struct Reservation {
    major: u64,
    minor: u64,
    program: u32,
    subject: HeapPtr32,
    ticks: u64,
}

// @ref LLP 0003#2 — a short grant can otherwise skip the full flat
// prefilter and get a cheaper answer from the backtracker. The global
// delimiter scan already prices hits and misses. For other programs
// reserve only the cost of a proven miss, in code units.
fn scan_price(re: &CompiledRegExp, bytes: &[u8], wide: bool) -> Option<usize> {
    if re.flags & FLAG_G != 0 && matches!(re.fast_matcher, FastMatcher::RequiredByte(_)) {
        let input = if wide {
            RegExpInput::Utf16(bytes)
        } else {
            RegExpInput::Latin1(bytes)
        };
        return crate::regexp_exec_fast::pairs::charge(re, input);
    }
    if wide {
        let required = match re.fast_matcher {
            FastMatcher::RequiredByte(byte) => byte,
            _ => re.required_ascii_byte?,
        };
        return crate::simd::find_u16_le_bytes_simd(bytes, required.into())
            .is_none()
            .then_some(bytes.len() / 2);
    }
    match re.fast_matcher {
        FastMatcher::RequiredByte(_) | FastMatcher::FirstByteMask { .. } => {
            re.fast_matcher.try_exec_all_latin1(
                RegExpInput::Latin1(bytes),
                re.flags & FLAG_G != 0,
                re.flags,
                re.num_captures,
            )?;
        }
        _ => return None,
    }
    Some(bytes.len())
}

// Only a linear prefilter can establish the cost without running the
// backtracker. Keep the bound independent of the guest's step quantum.
pub(super) fn replace(
    vm: &mut Vm,
    re: &CompiledRegExp,
    id: u32,
    subject: HeapPtr32,
    regex: Value,
    replacement: Value,
) -> bool {
    if !stepped_outer(vm)
        || re.flags & FLAG_Y != 0
        || !crate::regexp_es2024::is_plain_fast_regexp_replace(vm, regex)
    {
        return false;
    }
    let remaining = vm.available_fuel();
    let (bytes, wide, _, _) = unsafe { crate::string::string_parts(&vm.heap, subject) };
    if bytes.len() > TRIAL_BYTES || remaining == 0 {
        return false;
    }
    let units = (bytes.len() >> usize::from(wide)) as u64;
    let limit = if re.flags & FLAG_G != 0 && matches!(re.fast_matcher, FastMatcher::RequiredByte(_))
    {
        units * 7 + 4
    } else {
        units
    };
    if remaining >= limit {
        return false;
    }
    let text = Value::from_string(subject);
    let args = [regex, replacement];
    if !direct(vm, text, &args, BuiltinId::StringReplace) {
        return false;
    }
    let slot = &mut vm.regexp_scratch.get_or_insert_default().reservation;
    let major = vm.heap.major_gcs;
    let minor = vm.heap.minor_gcs;
    let ticks = if let Some(r) = slot
        .take()
        .filter(|r| r.major == major && r.minor == minor && r.program == id && r.subject == subject)
    {
        r.ticks
    } else {
        let Some(n) = scan_price(re, bytes, wide) else {
            return false;
        };
        n as u64
    };
    if ticks <= remaining || ticks > MAX_BACKTRACK_STEPS as u64 {
        return false;
    }
    *slot = Some(Reservation {
        major,
        minor,
        program: id,
        subject,
        ticks,
    });
    vm.defer_unpaid_charge(ticks)
}

// @ref LLP 0037.000#227 — the failing matcher has not published a span,
// changed lastIndex, or entered a callback. Never lend to the backtracker.
// Recheck the saved instruction and its operands before retaining anything.
fn short(vm: &Vm, steps: usize) -> bool {
    (1..TRIAL_STEPS).contains(&steps) && stepped(vm)
}

// For a direct test or exec the caller has already proved integer
// lastIndex. A non-global string match shares the exec path.
pub(super) fn read(
    vm: &mut Vm,
    receiver: Option<HeapPtr32>,
    subject: HeapPtr32,
    steps: usize,
    method: BuiltinId,
) -> bool {
    let Some(receiver) = receiver else {
        return false;
    };
    let rx = Value::from_object(receiver);
    let text = Value::from_string(subject);
    short(vm, steps)
        && crate::regexp_es2024::is_plain_fast_regexp_replace(vm, rx)
        && (direct(vm, rx, &[text], method)
            || (method == BuiltinId::RegExpExec && direct(vm, text, &[rx], BuiltinId::StringMatch)))
        && vm.defer_unpaid_charge(steps as u64 + 1)
}

// The flat operation collects all offsets before it writes lastIndex.
// A replacement here is a primitive string or an unevaluated callback.
pub(super) fn flat(
    vm: &mut Vm,
    subject: HeapPtr32,
    rx: Value,
    replacement: Option<Value>,
    steps: usize,
) -> bool {
    // @ref LLP 0003#2 — in a mutable realm only retry a resolved
    // call on primitive text. The plain RegExp checks precede every
    // observable lookup in the direct replace and match paths.
    if !(1..TRIAL_STEPS).contains(&steps)
        || !stepped_outer(vm)
        || !crate::regexp_es2024::is_plain_fast_regexp_replace(vm, rx)
    {
        return false;
    }
    let text = Value::from_string(subject);
    let same = match replacement {
        Some(value) => {
            direct(vm, text, &[rx, value], BuiltinId::StringReplace)
                || (vm.locked_down && direct(vm, text, &[rx, value], BuiltinId::StringReplaceAll))
        }
        None => direct(vm, text, &[rx], BuiltinId::StringMatch),
    };
    same && vm.defer_unpaid_charge(steps as u64 + 1)
}

pub(super) fn literal(vm: &mut Vm, args: &[Value; 3], steps: usize) -> bool {
    if !short(vm, steps) {
        return false;
    }
    let Some((
        DecodedOp::CallBuiltin {
            bid, base, argc: 3, ..
        },
        regs,
        _,
    )) = crate::fast_paths::saved_call(vm)
    else {
        return false;
    };
    let base = usize::from(base);
    bid == BuiltinId::RegExpLitTest as u16
        && regs.get(base..base + 3) == Some(args.as_slice())
        && vm.defer_unpaid_charge(steps as u64 + 1)
}
