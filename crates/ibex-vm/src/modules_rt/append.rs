//! @ref LLP 0032.003#2.3 — verify an array walk and its captured string accumulator.
use crate::builtin_ids::BuiltinId;
use ibex_bc::decode::{DecodedInst, DecodedOp as Op};
use ibex_value::Value;

pub struct Append {
    pub capture: u8,
    pub result: u64,
}

// Recognize a single captured += with an optional null check and a
// constant return. Follow only the non-null path, guarded on string input.
pub fn accumulator(code: &[DecodedInst]) -> Option<Append> {
    let Op::GetUpval { dst: cell, idx } = code.first()?.op else {
        return None;
    };
    if cell == 0 {
        return None;
    }
    let mut body = &code[1..];
    if let [null, cmp, skip, rest @ ..] = body
        && let Op::LoadNull(n) = null.op
        && let Op::StrictNeq { dst, a: 0, b } = cmp.op
        && let Op::JFalse { cond, .. } = skip.op
        && b == n
        && cond == dst
        && ![n, dst].iter().any(|&r| r == cell || r == 0)
    {
        body = rest;
    } else if let [null, skip, rest @ ..] = body
        && let Op::LoadNull(n) = null.op
        && let Op::JStrictEq { a: 0, b, .. } = skip.op
        && n == b
        && n != 0
        && n != cell
    {
        body = rest;
    }
    let [load, add, store, tail @ ..] = body else {
        return None;
    };
    let Op::LoadCell {
        dst: lhs,
        cell: src,
    } = load.op
    else {
        return None;
    };
    let Op::Add { dst: sum, a, b: 0 } = add.op else {
        return None;
    };
    if src != cell
        || lhs == 0
        || lhs == cell
        || a != lhs
        || sum == cell
        || store.op != (Op::StoreCell { cell, val: sum })
    {
        return None;
    }
    let result = match tail {
        [ret] if ret.op == Op::RetUndef => Value::UNDEFINED.0,
        [lit, ret] => {
            let Op::Ret(r) = ret.op else { return None };
            match lit.op {
                Op::LoadTrue(d) if d == r => Value::TRUE.0,
                Op::LoadFalse(d) if d == r => Value::FALSE.0,
                Op::LoadUndef(d) if d == r => Value::UNDEFINED.0,
                _ => return None,
            }
        }
        _ => return None,
    };
    Some(Append {
        capture: idx,
        result,
    })
}

pub enum Step {
    Unit,
    Postfix(u8),
}

// @ref LLP 0032.009#15 — only the expanded increment writes scratch registers.
pub fn unit_step(step: &[DecodedInst], index: u8) -> Option<Step> {
    Some(match step {
        [inc]
            if inc.op
                == (Op::IncDec {
                    dst: index,
                    old: index,
                    delta: 1,
                }) =>
        {
            Step::Unit
        }
        [inc]
            if inc.op
                == (Op::AddI8N {
                    dst: index,
                    src: index,
                    imm: 1,
                }) =>
        {
            Step::Unit
        }
        [save, one, inc]
            if let Op::Mov { dst: base, src } = save.op
                && src == index
                && one.op
                    == (Op::LoadI8 {
                        dst: base.checked_add(1)?,
                        imm: 1,
                    })
                && inc.op
                    == (Op::CallBuiltin {
                        dst: index,
                        bid: BuiltinId::BigIntStep as u16,
                        base,
                        argc: 2,
                    }) =>
        {
            Step::Postfix(base)
        }
        _ => return None,
    })
}

/// Register roles and interpreter continuation PCs for one call per element.
pub struct MethodLoop {
    pub header: usize,
    pub array: u8,
    pub index: u8,
    pub len: u8,
    pub skip: i32,
    pub recv: u8,
    pub callee: u8,
    pub atom: u16,
    pub ic: u8,
    pub arg: u8,
    pub out: u8,
    pub step: Step,
    #[cfg(target_arch = "x86_64")]
    pub exit: usize,
    #[cfg(target_arch = "x86_64")]
    pub elem: usize,
    #[cfg(target_arch = "x86_64")]
    pub call: usize,
    pub back: usize,
}

pub fn select(body: &[DecodedInst]) -> Option<MethodLoop> {
    if !(8..=11).contains(&body.len()) {
        return None;
    }
    let Op::GetLength {
        dst: len,
        obj: array,
    } = body.first()?.op
    else {
        return None;
    };
    let (skip, rest) = match &body[1..] {
        [adjust, rest @ ..]
            if adjust.op
                == (Op::AddI8N {
                    dst: len,
                    src: len,
                    imm: -1,
                }) =>
        {
            (1, rest)
        }
        rest => (0, rest),
    };
    let [test, exit, method, elem, call, step @ .., back] = rest else {
        return None;
    };
    let (Op::JLess {
        a: index,
        b,
        target,
    }
    | Op::JLessN {
        a: index,
        b,
        target,
    }) = test.op
    else {
        return None;
    };
    if b != len || target != method.pc || !matches!(exit.op, Op::Jmp { .. } | Op::Jmp32 { .. }) {
        return None;
    }
    let Op::GetById {
        dst: callee,
        obj: recv,
        atom,
        ic,
    } = method.op
    else {
        return None;
    };
    let Op::GetByVal { dst: arg, obj, key } = elem.op else {
        return None;
    };
    let Op::CallThis1 {
        dst: out,
        callee: f,
        this_r,
        a0,
    } = call.op
    else {
        return None;
    };
    if (obj, key, f, this_r, a0) != (array, index, callee, recv, arg) || arg == callee {
        return None;
    }
    let step = unit_step(step, index)?;
    // The length, method, element and call result are the only writes
    // before the increment. The expanded step also writes its argument pair.
    let live = [index, recv, array];
    if [len, callee, arg, out].iter().any(|r| live.contains(r))
        || matches!(step, Step::Postfix(base) if live.contains(&base) || live.contains(&(base + 1)))
        || index == recv
        || index == array
        || recv == array
    {
        return None;
    }
    Some(MethodLoop {
        header: body[0].pc,
        array,
        index,
        len,
        skip,
        recv,
        callee,
        atom,
        ic,
        arg,
        out,
        step,
        #[cfg(target_arch = "x86_64")]
        exit: exit.pc,
        #[cfg(target_arch = "x86_64")]
        elem: elem.pc,
        #[cfg(target_arch = "x86_64")]
        call: call.pc,
        back: back.pc,
    })
}

// @ref LLP 0037.000#15 — dispatch records a verified location, never a live method or cell.
#[cfg(all(not(feature = "jit"), target_arch = "aarch64", target_vendor = "apple"))]
pub(super) fn classify(f: &crate::abi::FuncExecMeta, code: &[u8]) -> Option<(u8, u32)> {
    use ibex_bc::{
        Opcode,
        decode::{decode_all, decode_inst},
    };
    let allowed = ibex_bc::FUNC_FLAG_NON_CONSTRUCTOR | ibex_bc::FUNC_FLAG_NO_PROTOTYPE;
    if f.flags & !allowed != 0 {
        return None;
    }
    if f.num_params == 1
        && f.num_ics == 0
        && code.len() <= 32
        && code.first()? == &(Opcode::GetUpval as u8)
    {
        let leaf = accumulator(&decode_all(code).ok()?)?;
        if u16::from(leaf.capture) >= f.num_upvalues {
            return None;
        }
        let result = if leaf.result == Value::TRUE.0 {
            1
        } else if leaf.result == Value::FALSE.0 {
            2
        } else {
            0
        };
        return Some((crate::abi::aot_kind::APPEND_LEAF, u32::from(leaf.capture) | result << 8));
    }
    if f.num_ics == 0
        || !code.contains(&(Opcode::CallThis1 as u8))
        || !code.contains(&(Opcode::GetLength as u8))
        || !code.contains(&(Opcode::GetByVal as u8))
    {
        return None;
    }
    let mut pc = 0;
    while pc < code.len() && pc <= u16::MAX as usize {
        let header = decode_inst(code, pc).ok()?;
        pc += header.len;
        if header.opcode != Opcode::GetLength {
            continue;
        }
        // Eight instructions, or nine when length - 1 skips the final item.
        let mut body = [header; 9];
        let skip = usize::from(code.get(pc) == Some(&(Opcode::AddI8N as u8)));
        let body = &mut body[..8 + skip];
        let mut next = pc;
        for ins in &mut body[1..] {
            *ins = decode_inst(code, next).ok()?;
            next += ins.len;
        }
        if let Some(scan) = select(body)
            && matches!(scan.step, Step::Unit)
            && matches!(body.last()?.op, Op::Jmp { target } | Op::Jmp32 { target } if target == header.pc)
        {
            let method = body[3 + skip].pc;
            let offset = u8::try_from(method - header.pc).ok()?;
            return Some((
                crate::abi::aot_kind::APPEND_LOOP,
                header.pc as u32 | u32::from(offset) << 16 | (skip as u32) << 24,
            ));
        }
    }
    None
}

#[cfg(all(
    test,
    not(feature = "jit"),
    target_arch = "aarch64",
    target_vendor = "apple"
))]
mod tests {
    use crate::{RunOutcome, Vm, VmConfig};

    #[test]
    fn append_preserves_reads_replacement_and_fuel() {
        let source = r#"
            function writer() {
                let text = "";
                return {
                    add(x) { if (x !== null) text += x; return true; },
                    read() { return text; }
                };
            }
            function emit(dst, items) {
                let i = 0;
                for (; i < items.length - 1; ++i) dst.add(items[i]);
                return i;
            }
            function all(dst, items) {
                for (let i = 0; i < items.length; i++) dst.add(items[i]);
            }
            const w = writer(), original = w.add;
            const prefix = "a".repeat(17000);
            const n = emit(w, [prefix, "A", "B", "C", null, "春", "skip"]);
            let converted = 0, reads = 0, replacement = "";
            all(w, ["D", "E", { toString() {
                ++converted;
                w.add = x => { replacement += x; };
                return "!";
            }}, "F", "G"]);
            Object.defineProperty(w, "add", {get() { ++reads; return original; }});
            all(w, ["H", "I"]);
            const text = w.read();
            if (text.slice(0, prefix.length) !== prefix) throw "prefix";
            globalThis.answer = [n, text.slice(prefix.length), converted, reads, replacement].join("/");
        "#;
        let bytes = ibex_compile::compile_source(source, &Default::default()).unwrap();
        let run = |step, alternate: Option<bool>| {
            let mut vm = Vm::new(VmConfig {
                fuel_budget: step,
                lockdown: false,
                ..Default::default()
            })
            .unwrap();
            vm.load_module(bytes.clone()).unwrap();
            vm.verify_all_modules().unwrap();
            if alternate.is_some() {
                vm.select_alternate_methods();
            }
            let mut seen = [false; 4];
            for f in vm.current_module_mut().unwrap().funcs.iter_mut() {
                match f.pad0 {
                    // The replacement captures a different cell and returns undefined.
                    crate::abi::aot_kind::APPEND_LEAF if f.pad1 == 0 => seen[0] = true,
                    crate::abi::aot_kind::APPEND_LEAF if f.pad1 == 1 << 8 => seen[1] = true,
                    crate::abi::aot_kind::APPEND_LOOP => seen[2 + (f.pad1 >> 24) as usize] = true,
                    _ => continue,
                }
                if alternate == Some(false) {
                    f.pad0 = 0;
                }
            }
            if alternate.is_some() {
                assert_eq!(seen, [true; 4]);
            }
            let mut output = vm.run_loaded_module_stepped().unwrap();
            let mut pauses = Vec::new();
            while matches!(output, RunOutcome::OutOfFuel) {
                pauses.push(vm.fuel_spent());
                assert!(pauses.len() < 1000);
                output = vm.resume_with_fuel(step).unwrap();
            }
            let answer = vm.get_global("answer");
            assert_eq!(vm.format_value(answer), "6/ABC春DE!HI/1/2/FG");
            (vm.fuel_spent(), pauses)
        };
        for step in [u64::MAX, 1, 3, 9] {
            let plain = run(step, Some(false));
            assert_eq!(run(step, Some(true)), plain);
            assert_eq!(run(step, None), plain);
        }
    }
}
