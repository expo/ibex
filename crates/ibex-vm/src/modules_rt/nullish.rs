//! @ref LLP 0037.000#12 — recognize a no-call path through a sparse callback loop.
use ibex_bc::Opcode;
use ibex_bc::decode::{DecodedOp as Op, decode_inst};

pub(super) use crate::abi::aot_kind::NULLISH_SCAN;

/// Record four PCs in the existing initializer word. Only follow the path where
/// the first indexed read is null, the second is undefined and the sentinel
/// differs from undefined. Unrelated branches may perform arbitrary effects.
pub(super) fn classify(code: &[u8]) -> Option<u32> {
    if !(32..=256).contains(&code.len())
        || !(code.contains(&(Opcode::JNullish8 as u8)) || code.contains(&(Opcode::JNullish as u8)))
    {
        return None;
    }
    let mut pc = 0;
    while pc < code.len() {
        let di = decode_inst(code, pc).ok()?;
        if let Op::GetLength { dst, obj } = di.op
            && let Some(info) = path(code, pc, dst, obj)
        {
            return Some(info);
        }
        pc += di.len;
    }
    None
}

fn path(code: &[u8], header: usize, length: u8, array: u8) -> Option<u32> {
    use Op::*;
    let at = |pc| decode_inst(code, pc).ok();
    let check = at(header + Opcode::GetLength.byte_len())?;
    let (JLess { a: index, b, target: left } | JLessN { a: index, b, target: left }) = check.op else {
        return None;
    };
    let GetByVal { dst: x, obj: first, key } = at(left)?.op else {
        return None;
    };
    let literal = at(left + Opcode::GetByVal.byte_len())?;
    let LoadNull(y) = literal.op else { return None };
    let test = at(literal.pc + literal.len)?;
    if b != length
        || index == length
        || key != index
        || left <= check.pc
        || x == y
        || !matches!(test.op, JStrictNeq { a, b, .. } if a == x && b == y)
    {
        return None;
    }
    let right = test.pc + test.len;
    let GetByVal { dst: z, obj: second, key } = at(right)?.op else {
        return None;
    };
    let branch = at(right + Opcode::GetByVal.byte_len())?;
    let JNullish { cond, target: tail } = branch.op else {
        return None;
    };
    let load = at(tail)?;
    let LoadUndef(out) = load.op else { return None };
    let cmp = at(tail + load.len)?;
    let JStrictNeq { a, b: token, target } = cmp.op else {
        return None;
    };
    let step = at(target)?;
    if key != index
        || cond != z
        || tail <= branch.pc
        || a != out
        || target <= cmp.pc
        || step.op != (AddI8N { dst: index, src: index, imm: 1 })
        || at(step.pc + step.len)?.op != (Jmp { target: header })
    {
        return None;
    }
    // Every invariant must survive all register writes. Temporaries can alias
    // one another because the dispatcher commits them in bytecode order.
    let writes = [length, x, y, z, out];
    if [array, first, second, token].iter().any(|&r| r == index || writes.contains(&r))
        || writes.contains(&index)
    {
        return None;
    }
    Some(u32::from_le_bytes([header as u8, left as u8, right as u8, tail as u8]))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{RunOutcome, Vm, VmConfig};

    const SOURCE: &str = r#"
        function walk(mask, slots, absent) {
            for (let i=0; i<mask.length; i++) {
                if (mask[i]===null) {
                    const out=slots[i]?.call(null,i);
                    if (out===absent) return i;
                }
            }
            return -1;
        }
        let calls=0;
        const mask=new Array(21).fill(null), slots=new Array(21).fill(undefined);
        const a=walk(mask,slots,undefined);
        slots[6]=i=>{calls++;slots[12]=j=>{calls++;return j;};return i;};
        const b=walk(mask, slots, 12);
        mask[6]=false;
        const c=walk(mask, slots, false);
        delete slots[4];
        Object.setPrototypeOf(slots,{get 4(){calls++;return i=>i;}});
        const d=walk(mask, slots, 4);
        globalThis.answer=[a,b,c,d,calls].join('/');
    "#;

    #[test]
    fn nullish_scan_preserves_getters_callbacks_and_pauses() {
        let bytes = ibex_compile::compile_source(SOURCE, &Default::default()).unwrap();
        let run = |step, alternate: Option<bool>| {
            let mut vm =
                Vm::new(VmConfig { fuel_budget: step, lockdown: false, ..VmConfig::default() }).unwrap();
            vm.load_module(bytes.clone()).unwrap();
            vm.verify_all_modules().unwrap();
            if let Some(enable) = alternate {
                vm.select_alternate_methods();
                let f = vm
                    .current_module_mut()
                    .unwrap()
                    .funcs
                    .iter_mut()
                    .find(|f| f.pad0 == NULLISH_SCAN)
                    .expect("missing nullish path");
                if !enable {
                    f.pad0 = 0;
                }
            }
            let mut outcome = vm.run_loaded_module_stepped().unwrap();
            let mut pauses = Vec::new();
            while matches!(outcome, RunOutcome::OutOfFuel) {
                pauses.push(vm.fuel_spent());
                assert!(pauses.len() < 1000);
                outcome = vm.resume_with_fuel(step).unwrap();
            }
            let answer = vm.get_global("answer");
            assert_eq!(vm.format_value(answer), "0/12/-1/4/4");
            (vm.fuel_spent(), pauses)
        };
        for step in [1, 3, 9, u64::MAX] {
            let plain = run(step, Some(false));
            assert_eq!(run(step, Some(true)), plain);
            assert_eq!(run(step, None), plain);
        }
    }

    #[test]
    fn nullish_scan_rejects_changed_increment_and_clobbered_operands() {
        let bytes = ibex_compile::compile_source(SOURCE, &Default::default()).unwrap();
        let view = ibex_bc::verify_module_header(&bytes).unwrap();
        let code = (0..view.header.num_functions)
            .find_map(|id| {
                let code = view.function_code(&view.function_meta(id)?)?;
                Some((code, classify(code)?.to_le_bytes()))
            })
            .unwrap();
        let (bytes, [_, left, right, tail]) = code;
        let mut invalid = bytes.to_vec();
        invalid[usize::from(right) + 1] = bytes[usize::from(left) + 2];
        assert_eq!(classify(&invalid), None);
        let mut invalid = bytes.to_vec();
        let branch = decode_inst(bytes, usize::from(tail) + Opcode::LoadUndef.byte_len()).unwrap();
        invalid[branch.op.jump_target().unwrap() + 3] = 2;
        assert_eq!(classify(&invalid), None);
    }
}
