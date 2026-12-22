//! @ref LLP 0037.000#12 — share the verified numeric limit check across dispatch modes.

use crate::abi::FuncExecMeta;
use crate::builtin_ids::BuiltinId;
use ibex_bc::{
    Opcode,
    decode::{DecodedInst, DecodedOp::*, decode_all},
};

/// The dispatch guard has already excluded primitive and nullish receivers.
/// On an object the single-argument Object.assign intrinsic is the identity.
/// Only fold the exact OrdinaryCallBindThis prologue emitted by spill.rs.
pub(super) fn decode(code: &[u8]) -> Option<Vec<DecodedInst>> {
    let mut ins = decode_all(code).ok()?;
    if let [load, check, global, jump, convert, body, ..] = ins.as_slice()
        && let LoadThis(this) = load.op
        && matches!(check.op, JNotNullish { cond, target } if cond == this && target == convert.pc)
        && matches!(global.op, LoadGlobal(r) if r == this)
        && matches!(jump.op, Jmp { target } if target == body.pc)
        && let CallBuiltin { dst, bid, base, argc: 1 } = convert.op
        && bid == BuiltinId::ObjectAssign as u16
        && dst == this
        && base == this
    {
        // Keep original PCs for branch validation in comparison.
        ins.drain(1..5);
    }
    Some(ins)
}

// @ref LLP 0037.000#219 — JIT and interpreter metadata have different readers.
pub(super) const LIMIT_GUARD: u8 = if cfg!(feature = "jit") { 27 } else { crate::abi::aot_kind::AOT_LIMIT };

// @ref LLP 0007.019#2.2 — the fallthrough reads no captures. A class
// method's restrictions on construction do not affect a property call.
pub(super) fn limit_guard(f: &FuncExecMeta, code: &[u8]) -> bool {
    let allowed = ibex_bc::FUNC_FLAG_NON_CONSTRUCTOR | ibex_bc::FUNC_FLAG_NO_PROTOTYPE;
    code.len() <= 192
        && code.first() == Some(&(Opcode::LoadThis as u8))
        && f.num_params == 1
        && f.num_ics >= 3
        && f.flags & !allowed == 0
        && returns_within_limit(code)
        && std::env::var_os("IBEX_JIT_NO_LIMIT_GUARD").is_none()
}

fn returns_within_limit(code: &[u8]) -> bool {
    let Some(ins) = decode(code) else { return false };
    let [load, field, add, child, limit, check, jump, .., ret] = ins.as_slice() else {
        return false;
    };
    let LoadThis(this) = load.op else { return false };
    let GetById { dst: pos, obj, ic: 0, .. } = field.op else {
        return false;
    };
    let Add { dst: sum, a, b: 0 } = add.op else {
        return false;
    };
    let GetById { dst: owner, obj: from, ic: 1, .. } = child.op else {
        return false;
    };
    let GetById { dst: len, obj: base, ic: 2, .. } = limit.op else {
        return false;
    };
    this != 0
        && pos != 0
        && this != pos
        && this != sum
        && owner != sum
        && len != sum
        && (obj, a, from, base) == (this, pos, this, owner)
        && matches!(check.op, JLess { a, b, .. } if (a, b) == (len, sum))
        && matches!(jump.op, Jmp { target } if target == ret.pc)
        && matches!(ret.op, RetUndef)
        && ibex_bc::decode::distinct_inline_caches(code, &ins)
}

#[test]
fn limit_guard_requires_live_inputs_private_caches_and_a_forward_return() {
    use Opcode as Op;
    let code = [
        Op::LoadThis as u8,
        5,
        Op::GetById8 as u8,
        2,
        5,
        3,
        0,
        Op::Add as u8,
        1,
        2,
        0,
        Op::GetById8 as u8,
        3,
        5,
        2,
        1,
        Op::GetById8 as u8,
        2,
        3,
        5,
        2,
        Op::JLess8 as u8,
        2,
        1,
        6,
        Op::Jmp8 as u8,
        8,
        Op::CallProp1_8 as u8,
        2,
        5,
        1,
        9,
        3,
        Op::RetUndef as u8,
    ];
    assert!(returns_within_limit(&code));
    let mut f = FuncExecMeta {
        num_params: 1,
        num_ics: 4,
        num_upvalues: 1,
        flags: ibex_bc::FUNC_FLAG_NON_CONSTRUCTOR | ibex_bc::FUNC_FLAG_NO_PROTOTYPE,
        ..FuncExecMeta::default()
    };
    assert_eq!(limit_guard(&f, &code), std::env::var_os("IBEX_JIT_NO_LIMIT_GUARD").is_none());
    f.flags |= ibex_bc::FUNC_FLAG_CLASS_CTOR;
    assert!(!limit_guard(&f, &code));
    f.flags = 0;
    f.num_params = 2;
    assert!(!limit_guard(&f, &code));
    f.num_params = 1;
    f.num_ics = 2;
    assert!(!limit_guard(&f, &code));
    for (offset, value) in [
        (1, 0),
        (3, 0),
        (3, 5),
        (4, 1),
        (6, 1),
        (8, 5),
        (9, 3),
        (10, 4),
        (12, 1),
        (13, 2),
        (15, 2),
        (17, 1),
        (18, 5),
        (20, 1),
        (22, 3),
        (23, 3),
        (26, 2),
        (32, 0),
        (32, 1),
        (32, 2),
    ] {
        let mut bad = code;
        bad[offset] = value;
        assert!(!returns_within_limit(&bad), "byte {offset}");
    }
}

#[test]
fn limit_guard_respects_growth_coercion_getters_and_fuel() {
    use crate::{RunOutcome, Vm, VmConfig};
    let src = r#"
        class Writer {
          check(n) {
            const end = this.pos + n;
            if (this.view.byteLength < end) this.grow(end);
          }
          grow(n) { this.need = n; }
        }
        const w = new Writer(), buf = new ArrayBuffer(32);
        w.pos = 7; w.view = new DataView(buf, 4, 16); w.need = 0;
        function argument() { return 9; }
        for (let i = 0; i < 80; ++i) {
          if (w.check(9) !== undefined || w.check(argument()) !== undefined) throw 1;
        }
        if (w.need) throw 2;
        w.check(10);
        if (w.need !== 17) throw 3;
        let reads = 0;
        Object.defineProperty(DataView.prototype, "byteLength", {
          get() { ++reads; return 6; }
        });
        w.check(1);
        if (reads !== 1 || w.need !== 8) throw 4;
        w.view = { byteLength: 10 };
        for (let i = 0; i < 40; ++i) w.check(3);
        w.check(3.5);
        if (w.need !== 10.5) throw 5;
        w.check({ valueOf() { ++reads; w.view = { byteLength: 0 }; return 2; } });
        if (reads !== 2 || w.need !== 9) throw 6;
        w.check(NaN);
        if (w.need !== 9) throw 7;
        Object.defineProperty(w, "pos", { get() { ++reads; throw 8; } });
        try { w.check(1); throw 9; } catch (e) { if (e !== 8 || reads !== 3) throw e; }
        Writer.prototype.check = function () { return 11; };
        globalThis.answer = w.check(5);
    "#;
    let code = ibex_compile::compile_source(src, &ibex_compile::CompileOptions::classic_script()).unwrap();
    for step in [1, 2, 7, u64::MAX] {
        let run = |classify: bool| {
            let mut vm =
                Vm::new(VmConfig { lockdown: false, fuel_budget: step, ..VmConfig::default() }).unwrap();
            #[cfg(feature = "jit")]
            if classify {
                vm.jit_hotness_threshold = 2;
                vm.jit_compile_hook = Some(Box::new(|_, _, _| None));
            }
            vm.load_module(code.clone()).unwrap();
            // Without a JIT hook, compare against ordinary verified frame
            // entry by clearing just the limit hint before execution.
            #[cfg(not(feature = "jit"))]
            if !classify {
                for id in 0..vm.modules[0].funcs.len() {
                    vm.ensure_verified(id as u32).unwrap();
                    let f = &mut vm.modules[0].funcs[id];
                    if f.pad0 == LIMIT_GUARD {
                        f.pad0 = 0;
                    }
                }
            }
            let mut result = vm.run_loaded_module_stepped().unwrap();
            let mut stops = Vec::new();
            while matches!(result, RunOutcome::OutOfFuel) {
                stops.push(vm.fuel_spent());
                result = vm.resume_with_fuel(step).unwrap();
            }
            assert!(matches!(result, RunOutcome::Completed(_)));
            assert_eq!(vm.get_global("answer").as_f64(), Some(11.0));
            // @ref LLP 0037.000#139 — this Linux feature classifies linked
            // entries only. Check both sides of the binding boundary.
            #[cfg(all(feature = "aot-checked-methods", target_arch = "x86_64", target_os = "linux"))]
            {
                assert!(vm.modules[0].funcs.iter().all(|f| f.pad0 != LIMIT_GUARD));
                if classify {
                    // Execution has completed. This entry is never invoked.
                    unsafe extern "C" fn entry(
                        _: *mut crate::abi::VmState,
                        _: *mut crate::abi::CallFrame,
                        _: *mut u64,
                    ) -> i32 {
                        unreachable!()
                    }
                    vm.verify_all_modules().unwrap();
                    for id in 0..vm.modules[0].funcs.len() {
                        vm.bind_preverified_aot_func(id as u32, entry).unwrap();
                    }
                }
            }
            assert_eq!(
                vm.modules[0].funcs.iter().filter(|f| f.pad0 == LIMIT_GUARD).count(),
                usize::from(classify && std::env::var_os("IBEX_JIT_NO_LIMIT_GUARD").is_none())
            );
            (stops, vm.fuel_spent())
        };
        assert_eq!(run(true), run(false));
    }
}
