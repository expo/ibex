//! @ref LLP 0037.000#16 — batch descending array pushes at a verified CallThis1.
use crate::abi::FuncExecMeta;
use ibex_bc::{
    Opcode,
    decode::{DecodedInst, DecodedOp as Op, decode_all, distinct_inline_caches},
};

use crate::abi::aot_kind::AOT_REVERSE_PUSH as REVERSE_PUSH;

pub(super) fn classify(f: &FuncExecMeta, code: &[u8]) -> Option<(u8, u32)> {
    let allowed = ibex_bc::FUNC_FLAG_NON_CONSTRUCTOR | ibex_bc::FUNC_FLAG_NO_PROTOTYPE;
    if f.flags & !allowed != 0
        || f.num_ics == 0
        || code.len() > u16::MAX as usize
        || !code.contains(&(Opcode::CallThis1 as u8))
        || !code.contains(&(Opcode::LoadZero as u8))
        || !code.contains(&(Opcode::GetByVal as u8))
        || !code.contains(&(Opcode::AddI8N as u8))
        || !(code.contains(&(Opcode::JLeN8 as u8)) || code.contains(&(Opcode::JLeN as u8)))
    {
        return None;
    }
    let ins = decode_all(code).ok()?;
    let plan = ins.windows(8).find_map(select)?;
    distinct_inline_caches(code, &ins).then_some((REVERSE_PUSH, plan))
}

fn select(body: &[DecodedInst]) -> Option<u32> {
    let [zero, test, exit, method, read, call, dec, back] = body else {
        return None;
    };
    let (
        Op::LoadZero(z),
        Op::JLeN {
            a,
            b: index,
            target,
        },
    ) = (zero.op, test.op)
    else {
        return None;
    };
    if a != z
        || target != method.pc
        || !matches!(exit.op, Op::Jmp { .. } | Op::Jmp32 { .. })
        || !matches!(back.op, Op::Jmp { target } | Op::Jmp32 { target } if target == zero.pc)
    {
        return None;
    }
    let Op::GetById {
        dst: callee,
        obj: recv,
        ic,
        ..
    } = method.op
    else {
        return None;
    };
    let Op::GetByVal {
        dst: arg,
        obj: src,
        key,
    } = read.op
    else {
        return None;
    };
    let Op::CallThis1 {
        dst,
        callee: f,
        this_r,
        a0,
    } = call.op
    else {
        return None;
    };
    if (key, f, this_r, a0) != (index, callee, recv, arg)
        || dec.op
            != (Op::AddI8N {
                dst: index,
                src: index,
                imm: -1,
            })
    {
        return None;
    }
    let mut roles = [z, index, callee, recv, arg, dst, src];
    roles.sort_unstable();
    if roles.windows(2).any(|pair| pair[0] == pair[1]) {
        return None;
    }
    // The fixed-width read immediately precedes the call. C reads both
    // instructions there and checks the live method after the first lookup.
    Some(call.pc as u32 | u32::from(z) << 16 | u32::from(ic) << 24)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{RunOutcome, Vm, VmConfig};

    #[test]
    fn rejects_aliases_different_steps_and_wrong_edges() {
        use Opcode::*;
        #[rustfmt::skip]
        let code = [
            LoadZero as u8, 4,
            JLeN8 as u8, 4, 2, 6,
            Jmp8 as u8, 22,
            GetById8 as u8, 5, 0, 1, 3,
            GetByVal as u8, 6, 1, 2,
            CallThis1 as u8, 3, 5, 0, 6,
            AddI8N as u8, 2, 2, 255,
            Jmp8 as u8, (-26_i8) as u8,
        ];
        assert_eq!(
            select(&decode_all(&code).unwrap()),
            Some(17 | 4 << 16 | 3 << 24)
        );
        for (byte, new) in [
            (5, 11),
            (15, 2),
            (16, 6),
            (18, 1),
            (19, 0),
            (25, 1),
            (27, 232),
        ] {
            let mut changed = code;
            changed[byte] = new;
            assert!(
                select(&decode_all(&changed).unwrap()).is_none(),
                "byte {byte}"
            );
        }
    }

    #[test]
    fn reverse_preserves_method_order_partial_copies_and_backedge_fuel() {
        let source = r#"
            function copy(dst, src) {
                let i = src.length - 1;
                for (; i >= 0; --i) dst.push(src[i]);
                return i;
            }
            const dst = [];
            const end = copy(dst, ["a","b","c","d","e","f","g","h","i"]);
            copy(dst, ["x", 1.25, "y", , "z"]);
            const same = ["A","B"];
            copy(same, same);
            let reads = 0, later = "", caught = 0;
            const side = ["1", "2", "3", "4"];
            Object.defineProperty(side, "1", {get() {
                ++reads;
                dst.push = x => { later += x; };
                return "!";
            }});
            copy(dst, side);
            try { copy(Object.freeze(["-"]), ["k", "l"]); } catch (_) { ++caught; }
            globalThis.answer = [end, dst.join(""), same.join(""), reads, later, caught].join("/");
        "#;
        let bytes = ibex_compile::compile_source(source, &Default::default()).unwrap();
        let run = |step, enabled: bool| {
            let mut vm = Vm::new(VmConfig {
                fuel_budget: step,
                lockdown: false,
                ..Default::default()
            })
            .unwrap();
            vm.load_module(bytes.clone()).unwrap();
            vm.verify_all_modules().unwrap();
            let f = vm
                .current_module_mut()
                .unwrap()
                .funcs
                .iter_mut()
                .find(|f| f.pad0 == REVERSE_PUSH)
                .expect("verified reverse copy");
            if !enabled {
                f.pad0 = 0;
            }
            let mut output = vm.run_loaded_module_stepped().unwrap();
            let mut pauses = Vec::new();
            while matches!(output, RunOutcome::OutOfFuel) {
                pauses.push(vm.fuel_spent());
                assert!(pauses.len() < 1000);
                output = vm.resume_with_fuel(step).unwrap();
            }
            let answer = vm.get_global("answer");
            assert_eq!(vm.format_value(answer), "-1/ihgfedcbazy1.25x43!/ABBA/1/1/1");
            (vm.fuel_spent(), pauses)
        };
        for step in [u64::MAX, 1, 2, 7] {
            assert_eq!(run(step, true), run(step, false));
        }
    }
}
