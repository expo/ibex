//! Load the live subset of a wide capture run after pure branches at function entry.
//! @ref LLP 0007.014#2.4 — capture loads on forward entry paths

use super::{Instruction, Ir, Label, Opcode, Registers};

struct CaptureRun {
    dst: u8,
    upvalue: u8,
    count: u8,
}

impl CaptureRun {
    fn contains(&self, reg: u8) -> bool {
        reg.checked_sub(self.dst).is_some_and(|i| i < self.count)
    }

    fn guard_target(&self, inst: &Instruction) -> Option<Label> {
        match inst {
            Instruction::Branch {
                op:
                    Opcode::JTypeOf
                    | Opcode::JNullish
                    | Opcode::JNotNullish
                    | Opcode::JTrue
                    | Opcode::JFalse,
                regs,
                target,
                ..
            } if regs.len() == 1 && !self.contains(regs[0]) => Some(*target),
            _ => None,
        }
    }

    fn live_ranges(&self, live: Registers) -> Vec<(u8, u8)> {
        let mut ranges = Vec::new();
        for offset in (0..self.count).filter(|i| live.contains(self.dst + i)) {
            // Loading up to two unused slots can save a second interpreter dispatch.
            if let Some((_, end)) = ranges.last_mut()
                && offset - *end <= 3
            {
                *end = offset;
            } else {
                ranges.push((offset, offset));
            }
        }
        ranges
    }

    fn load(&self, start: u8, end: u8) -> Instruction {
        let dst = self.dst + start;
        let upvalue = self.upvalue + start;
        Instruction::Bytes(if start == end {
            vec![Opcode::GetUpval as u8, dst, upvalue]
        } else {
            vec![Opcode::GetUpvals as u8, dst, upvalue, end - start + 1]
        })
    }
}

fn executable(ir: &Ir, start: usize) -> Option<usize> {
    (start..ir.instructions.len()).find(|&i| match &ir.instructions[i] {
        Instruction::Bytes(bytes) => !bytes.is_empty(),
        Instruction::Branch { .. } => true,
        Instruction::Label(_) => false,
    })
}

pub(super) fn implicit_frame_read(bytes: &[u8]) -> bool {
    // Both read through the actual argument count, beyond the encoded registers.
    const CALL_SUPER_FORWARD: u16 = 415;
    bytes.first() == Some(&(Opcode::NewRestArray as u8))
        || (bytes.first() == Some(&(Opcode::CallBuiltin as u8))
            && u16::from_le_bytes([bytes[2], bytes[3]]) == CALL_SUPER_FORWARD)
}

pub(super) fn split(ir: &mut Ir) {
    let Some(head) = executable(ir, 0) else {
        return;
    };
    let Instruction::Bytes(bytes) = &ir.instructions[head] else {
        return;
    };
    let [op, dst, upvalue, count] = bytes[..] else {
        return;
    };
    if op != Opcode::GetUpvals as u8 || count < 12 {
        return;
    }
    let run = CaptureRun {
        dst,
        upvalue,
        count,
    };
    let Some(mut branch) = executable(ir, head + 1) else {
        return;
    };
    if let Instruction::Bytes(bytes) = &ir.instructions[branch]
        && bytes.first() == Some(&(Opcode::Mov as u8))
        && bytes[1..].iter().all(|&reg| !run.contains(reg))
    {
        let Some(next) = executable(ir, branch + 1) else {
            return;
        };
        branch = next;
    }
    let Some(target) = run.guard_target(&ir.instructions[branch]) else {
        return;
    };
    // A jump into this prefix could bypass the loads or reload a modified register.
    if ir.instructions[head + 1..branch]
        .iter()
        .any(|i| matches!(i, Instruction::Label(_)))
    {
        return;
    }
    let mut labels = vec![0; ir.labels];
    for (i, inst) in ir.instructions.iter().enumerate() {
        match inst {
            Instruction::Label(label) => labels[label.0] = i,
            Instruction::Bytes(bytes) if implicit_frame_read(bytes) => return,
            _ => {}
        }
    }
    let mut taken = labels[target.0];
    if taken <= branch {
        return;
    }
    // Each copied guard falls through to its own load sequence. The original
    // guard stays in place for other edges, whose captures are already loaded.
    let mut guards = Vec::new();
    let mut exits = vec![branch + 1];
    while guards.len() < 3 {
        let Some(i) = executable(ir, taken) else {
            return;
        };
        let Some(target) = run.guard_target(&ir.instructions[i]) else {
            break;
        };
        if labels[target.0] <= i {
            break;
        }
        guards.push(i);
        exits.push(i + 1);
        taken = labels[target.0];
    }
    exits.push(taken);

    let live = ir.liveness();
    let mut paths = Vec::new();
    let mut saves_six = false;
    for exit in exits {
        let Some(dest) = executable(ir, exit) else {
            return;
        };
        let ranges = run.live_ranges(live[exit]);
        let loaded: u16 = ranges.iter().map(|&(a, b)| u16::from(b - a) + 1).sum();
        saves_six |= loaded + 6 <= u16::from(count);
        paths.push((dest, ranges));
    }
    if !saves_six {
        return;
    }

    let entries: Vec<_> = (0..paths.len() - 1).map(|_| ir.label()).collect();
    let Instruction::Branch { target, .. } = &mut ir.instructions[branch] else {
        unreachable!()
    };
    *target = entries[0];
    let mut block = Vec::new();
    let mut destinations = Vec::new();
    for (path, (dest, ranges)) in paths.into_iter().enumerate() {
        if path > 0 {
            block.push((Instruction::Label(entries[path - 1]), None));
            if let Some(&i) = guards.get(path - 1) {
                let mut copy = ir.instructions[i].clone();
                let Instruction::Branch { target, .. } = &mut copy else {
                    unreachable!()
                };
                *target = entries[path];
                block.push((copy, ir.spans[i]));
            }
        }
        let label = ir.label();
        destinations.push((dest, label));
        for (start, end) in ranges {
            block.push((run.load(start, end), ir.spans[head]));
        }
        block.push((
            Instruction::Branch {
                op: Opcode::Jmp,
                regs: Vec::new(),
                imm: None,
                target: label,
                wide: false,
            },
            None,
        ));
    }
    ir.instructions[head] = Instruction::Bytes(Vec::new());
    // Destinations are all after the entry branch. Insert back to front so their
    // indices, including several paths to one destination, stay valid.
    destinations.sort_by_key(|&(dest, _)| std::cmp::Reverse(dest));
    for (dest, label) in destinations {
        ir.instructions.insert(dest, Instruction::Label(label));
        ir.spans.insert(dest, None);
    }
    let (ops, spans): (Vec<_>, Vec<_>) = block.into_iter().unzip();
    ir.instructions.splice(branch + 1..branch + 1, ops);
    ir.spans.splice(branch + 1..branch + 1, spans);
}

// @ref LLP 0007.014#2.4 — read the closure slot, not the contents of a captured cell.
pub(super) fn rematerialize(ir: &mut Ir, params: u16, temp_start: u16) {
    use super::{branch_reg_count, operands};
    if temp_start < params + 24 {
        return;
    }
    // Only the entry prefix can dominate every use without a CFG walk.
    // These are fixed slots, separate from the incoming arguments.
    let mut captures = [None; 256];
    let mut slots = Vec::new();
    let mut prefix = 0;
    for (i, inst) in ir.instructions.iter().enumerate() {
        let Instruction::Bytes(b) = inst else { break };
        if b.is_empty() {
            continue;
        }
        if b[0] != Opcode::GetUpval as u8 {
            break;
        }
        let r = b[1];
        if u16::from(r) < params || u16::from(r) >= temp_start || captures[r as usize].is_some() {
            return;
        }
        captures[r as usize] = Some(b[2]);
        slots.push(r);
        prefix = i + 1;
    }
    if slots.len() < 12 {
        return;
    }
    // Keep the entry load of a capture read in a loop without calls. Reloading
    // it there costs a large part of each iteration.
    let mut labels = vec![0; ir.labels];
    let mut last_call = 0;
    for (i, inst) in ir.instructions.iter().enumerate() {
        match inst {
            Instruction::Label(label) => labels[label.0] = i,
            Instruction::Bytes(b)
                if b.first() == Some(&(Opcode::Call as u8))
                    || b.first() == Some(&(Opcode::Construct as u8)) =>
            {
                last_call = i;
            }
            // An unbound target is ahead and still zero.
            Instruction::Branch { target, .. } if labels[target.0] > last_call => {
                for inst in &ir.instructions[labels[target.0]..=i] {
                    match inst {
                        Instruction::Bytes(b) if !b.is_empty() => {
                            for &p in operands(b).0 {
                                captures[b[usize::from(p)] as usize] = None;
                            }
                        }
                        Instruction::Branch { op, regs, .. } => {
                            for &r in &regs[..branch_reg_count(*op, regs.len())] {
                                captures[r as usize] = None;
                            }
                        }
                        _ => {}
                    }
                }
            }
            _ => {}
        }
    }
    slots.retain(|&r| captures[r as usize].is_some());
    if slots.len() < 12 || ir.handlers.iter().any(|h| captures[h.3 as usize].is_some()) {
        return;
    }
    // A closure slot is immutable. Its register must also have no other
    // definition, and no use hidden in a register window or argument list.
    for inst in &ir.instructions[prefix..] {
        match inst {
            Instruction::Bytes(b) if !b.is_empty() => {
                if implicit_frame_read(b)
                    || operands(b)
                        .1
                        .is_some_and(|p| captures[b[p] as usize].is_some())
                {
                    return;
                }
                match Opcode::from_u8(b[0]).unwrap() {
                    Opcode::GetUpval | Opcode::GetUpvals => return,
                    Opcode::Call | Opcode::Construct if u16::from(b[2]) < temp_start => return,
                    Opcode::CallBuiltin if u16::from(b[4]) < temp_start => return,
                    _ => {}
                }
            }
            Instruction::Branch {
                op: Opcode::IterNext | Opcode::IncAndJLessN,
                regs,
                ..
            } if captures[regs[0] as usize].is_some() => return,
            _ => {}
        }
    }
    // Insert after labels, before the actual read. On a loop backedge the
    // same loads run again. A suspended consumer resumes with its operands
    // in the frame. Distinct inputs occupy distinct scratch registers.
    let old = std::mem::take(&mut ir.instructions);
    let spans = std::mem::take(&mut ir.spans);
    ir.instructions.reserve(old.len());
    ir.spans.reserve(spans.len());
    for (i, (mut inst, span)) in old.into_iter().zip(spans).enumerate() {
        if i < prefix {
            if matches!(&inst, Instruction::Bytes(b) if !b.is_empty() && captures[b[1] as usize].is_none())
            {
                ir.instructions.push(inst);
                ir.spans.push(span);
            }
            continue;
        }
        let mut scratch = slots.iter();
        let mut rewrite = |r: &mut u8| {
            if let Some(idx) = captures[*r as usize] {
                *r = *scratch
                    .next()
                    .expect("capture prefix exceeds single instruction arity");
                ir.instructions
                    .push(Instruction::Bytes(vec![Opcode::GetUpval as u8, *r, idx]));
                ir.spans.push(span);
            }
        };
        match &mut inst {
            Instruction::Bytes(b) if !b.is_empty() => {
                for &p in operands(b).0 {
                    rewrite(&mut b[usize::from(p)]);
                }
            }
            Instruction::Branch { op, regs, .. } => {
                let len = branch_reg_count(*op, regs.len());
                for r in &mut regs[..len] {
                    rewrite(r);
                }
            }
            _ => {}
        }
        ir.instructions.push(inst);
        ir.spans.push(span);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wide_entry() -> Ir {
        let mut ir = Ir::default();
        for index in 0..12 {
            ir.emit(Opcode::GetUpval, &[12 + index, index]);
        }
        ir
    }

    #[test]
    fn materializes_operands_after_labels_and_keeps_immediates() {
        let mut ir = wide_entry();
        let other = ir.label();
        ir.branch(Opcode::JStrictEqI8, &[20, 23], other);
        ir.emit(Opcode::Add, &[24, 21, 22]);
        ir.emit(Opcode::Ret, &[24]);
        ir.bind(other);
        ir.emit(Opcode::LoadCell, &[24, 23]);
        ir.emit(Opcode::Ret, &[24]);
        rematerialize(&mut ir, 1, 25);
        assert_eq!(ir.instructions.len(), ir.spans.len());
        let Instruction::Branch { regs, .. } = &ir.instructions[1] else {
            panic!()
        };
        assert_eq!(regs, &[12, 23]);
        for (i, dst, idx) in [(0, 12, 8), (2, 12, 9), (3, 13, 10), (7, 12, 11)] {
            assert!(matches!(&ir.instructions[i], Instruction::Bytes(b)
                if b == &[Opcode::GetUpval as u8,dst,idx]));
        }
        assert!(matches!(&ir.instructions[6], Instruction::Label(_)));
        assert!(matches!(&ir.instructions[8], Instruction::Bytes(b)
            if b == &[Opcode::LoadCell as u8,24,12]));
    }

    #[test]
    fn keeps_entry_loads_of_captures_read_in_a_loop_without_calls() {
        let wide_loop = |call: bool| {
            let mut ir = wide_entry();
            ir.emit(Opcode::GetUpval, &[24, 12]);
            let top = ir.label();
            ir.bind(top);
            ir.emit(Opcode::Add, &[30, 30, 20]);
            if call {
                ir.emit(Opcode::Call, &[30, 31, 0]);
            }
            ir.branch(Opcode::JTrue, &[0], top);
            ir.emit(Opcode::Add, &[30, 30, 21]);
            rematerialize(&mut ir, 1, 30);
            ir
        };
        let ir = wide_loop(true);
        assert!(matches!(&ir.instructions[0], Instruction::Label(_)));
        let ir = wide_loop(false);
        assert_eq!(ir.instructions.len(), 6);
        assert!(matches!(&ir.instructions[0], Instruction::Bytes(b)
            if b == &[Opcode::GetUpval as u8, 20, 8]));
        assert!(matches!(&ir.instructions[2], Instruction::Bytes(b)
            if b == &[Opcode::Add as u8, 30, 30, 20]));
    }

    #[test]
    fn preserves_entry_when_a_capture_can_change_or_be_read_implicitly() {
        for (op, args) in [
            (Opcode::Mov, &[12, 0][..]),
            (Opcode::Call, &[24, 11, 2]),
            (Opcode::Construct, &[24, 11, 2]),
            (Opcode::NewRestArray, &[24, 0]),
            (Opcode::CallBuiltin, &[24, 159, 1, 25, 0]),
        ] {
            let mut ir = wide_entry();
            ir.emit(op, args);
            rematerialize(&mut ir, 1, 25);
            assert_eq!(ir.instructions.len(), 13);
        }
        let mut ir = wide_entry();
        let done = ir.label();
        ir.branch_iter_next(12, 0, 1, done);
        ir.bind(done);
        rematerialize(&mut ir, 1, 25);
        assert_eq!(ir.instructions.len(), 14);
    }

    fn guarded_entry(test_reg: u8) -> Ir {
        let mut ir = Ir::default();
        let taken = ir.label();
        ir.emit(Opcode::GetUpvals, &[8, 0, 16]);
        ir.branch(Opcode::JFalse, &[test_reg], taken);
        ir.emit(Opcode::Ret, &[8]);
        ir.bind(taken);
        ir.emit(Opcode::Ret, &[23]);
        ir
    }

    #[test]
    fn keeps_captures_for_tests_that_read_them_and_for_implicit_frame_reads() {
        for mut ir in [
            guarded_entry(8),
            {
                let mut ir = guarded_entry(0);
                ir.emit(Opcode::NewRestArray, &[2, 0]);
                ir
            },
            {
                let mut ir = guarded_entry(0);
                let [lo, hi] = 415_u16.to_le_bytes();
                ir.emit(Opcode::CallBuiltin, &[2, lo, hi, 5, 2]);
                ir
            },
        ] {
            split(&mut ir);
            assert!(
                matches!(&ir.instructions[0], Instruction::Bytes(b) if b[0] == Opcode::GetUpvals as u8)
            );
        }
    }
}
