//! @ref LLP 0037.000#47 — match only a complete, effect-free prefix descent.
//! Keep the structural check identical at selection and at module binding.
use crate::abi::AotEditRow;
use crate::builtin_ids::BuiltinId;
use ibex_bc::decode::{DecodedInst, DecodedOp, DecodedOp::*, decode_all};
use ibex_bc::{ModuleView, Opcode};

struct Path<'a>(&'a [DecodedInst]);

impl Path<'_> {
    fn pc(&self) -> Option<usize> {
        Some(self.0.first()?.pc)
    }

    fn take(&mut self) -> Option<DecodedOp> {
        let (i, rest) = self.0.split_first()?;
        self.0 = rest;
        Some(i.op)
    }

    // Every other taken branch must be forward. Only two backedges are charged.
    fn forward(&mut self, pc: usize) -> Option<()> {
        self.0 = &self.0[self.0.binary_search_by_key(&pc, |i| i.pc).ok()?..];
        Some(())
    }

    fn jump(&mut self) -> Option<()> {
        let Jmp { target } = self.take()? else {
            return None;
        };
        self.forward(target)
    }
}

fn distinct(regs: &[u8]) -> bool {
    regs.iter().enumerate().all(|(i, r)| !regs[..i].contains(r))
}

impl AotEditRow {
    pub fn is_map_prefix(&self) -> bool {
        matches!(self.reserved[1], 2 | 5) && self.reserved[0] != 0
    }

    /// @ref LLP 0037.000#117 — only a truthy map and the exact positive
    /// position test may lead back to the same prefix. The original resume
    /// address and its liveness proof still apply after every completed edge.
    fn closes_prefix_loop(&self, insts: &[DecodedInst]) -> bool {
        let Some(resume) = (self.pc as usize).checked_add(self.reserved[0] as usize) else {
            return false;
        };
        let mut p = Path(insts);
        if p.forward(resume).is_none() {
            return false;
        }
        if matches!(p.0.first().map(|i| i.op), Some(Jmp { .. })) && p.jump().is_none() {
            return false;
        }
        if let Some(JFalse { cond, .. }) = p.0.first().map(|i| i.op) {
            if cond != self.column {
                return false;
            }
            p.take();
        }
        matches!(p.take(), Some(JLess { a, b, target })
            if a == self.matrix && b == self.minimum && target == self.pc as usize)
    }

    pub fn is_map_chain(&self) -> bool {
        self.is_map_prefix() && self.reserved[1] == 5
    }

    /// The signed compiler additionally proves liveness at the resume PC.
    pub fn map_prefix_candidate(view: &ModuleView<'_>, fn_id: u32) -> Option<(Self, Vec<u8>)> {
        let meta = view.function_meta(fn_id)?;
        let code = view.function_code(&meta)?;
        if ![Opcode::GetByIdx, Opcode::CallThis2]
            .iter()
            .all(|&op| code.contains(&(op as u8)))
        {
            return None;
        }
        if ![Opcode::IterNext, Opcode::IterNext8]
            .iter()
            .any(|&op| code.contains(&(op as u8)))
        {
            return None;
        }
        ibex_bc::verify_function(view, fn_id).ok()?;
        let insts = decode_all(code).ok()?;
        // Other control paths must not prime the same IC for a different property.
        let mut seen = [false; 256];
        for inst in &insts {
            let ic = match inst.op {
                GetById { ic, .. }
                | PutById { ic, .. }
                | GetGlobalById { ic, .. }
                | PutGlobalById { ic, .. }
                | CallProp0 { ic, .. }
                | CallProp1 { ic, .. }
                | CallProp2 { ic, .. } => ic,
                _ => continue,
            };
            if std::mem::replace(&mut seen[ic as usize], true) {
                return None;
            }
        }
        let (mut row, omitted) =
            (0..insts.len()).find_map(|i| recognize(fn_id, Path(&insts[i..])))?;
        if row.closes_prefix_loop(&insts) {
            row.reserved[1] = 5;
        }
        Some((row, omitted))
    }
}

#[rustfmt::skip]
fn recognize(fn_id: u32, mut p: Path<'_>) -> Option<(AotEditRow, Vec<u8>)> {
    let pc = p.pc()?;
    let CallProp0 { dst: keys, obj: node, ic: keys_ic, .. } = p.take()? else { return None };
    let CallBuiltin { dst: array, bid, base, argc: 1 } = p.take()? else { return None };
    let JFalse { cond, target } = p.take()? else { return None };
    (bid == BuiltinId::IsFastArray as u16 && base == keys && cond == array).then_some(())?;
    p.forward(target)?;
    let IterOpen { dst: iter, src } = p.take()? else { return None };
    let GetById { dst: next, obj, ic: next_ic, .. } = p.take()? else { return None };
    let repeat = p.pc()?;
    let LoadTrue(done) = p.take()? else { return None };
    let IterNext { dst: value, iter: recv, next: method, .. } = p.take()? else { return None };
    (src == keys && obj == iter && recv == iter && method == next && p.take()? == LoadFalse(done)).then_some(())?;
    p.jump()?;

    let Mov { dst: k, src } = p.take()? else { return None };
    let JStrictEq { a, b: empty, target: skip } = p.take()? else { return None };
    let GetByVal { dst: x, obj: key, key: pos } = p.take()? else { return None };
    let GetByIdx { dst: y, obj, idx: 0 } = p.take()? else { return None };
    (src == value && a == k && obj == k && x != y &&
        p.take()? == JStrictNeq { a: x, b: y, target: skip }).then_some(())?;
    let mut reject = Path(p.0);
    reject.forward(skip)?;
    let JTrue { cond, .. } = reject.take()? else { return None };
    (cond == array && reject.take()? == Jmp { target: repeat }).then_some(())?;

    let GetGlobalById { dst: math, ic: global_ic, .. } = p.take()? else { return None };
    let GetById { dst: min, obj, ic: min_ic, .. } = p.take()? else { return None };
    let Sub { dst: left, a: length, b } = p.take()? else { return None };
    let GetLength { dst: size, obj: item } = p.take()? else { return None };
    let CallThis2 { dst: bound, callee, this_r, a0, a1 } = p.take()? else { return None };
    (obj == math && b == pos && item == k && callee == min && this_r == math &&
        a0 == left && a1 == size && distinct(&[math, min, left, size])).then_some(())?;

    let LoadI8 { dst: offset, imm: 1 } = p.take()? else { return None };
    let Jmp { target: test } = p.take()? else { return None };
    let increment = p.pc()?;
    (p.take()? == AddI8N { dst: offset, src: offset, imm: 1 } && p.pc()? == test).then_some(())?;
    let JLess { a, b, target: compare } = p.take()? else { return None };
    let Jmp { target: finish } = p.take()? else { return None };
    (a == offset && b == bound && p.pc()? == compare).then_some(())?;
    let AddN { dst: index, a, b } = p.take()? else { return None };
    let GetByVal { dst: u, obj, key: i } = p.take()? else { return None };
    let GetByVal { dst: v, obj: other, key: j } = p.take()? else { return None };
    (a == pos && b == offset && obj == key && i == index && other == k && j == offset &&
        u != v && p.take()? == JStrictEq { a: u, b: v, target: increment }).then_some(())?;

    // A partial match can execute arbitrary JavaScript. Never specialize that path.
    p.forward(finish)?;
    let CallProp1 { dst: child, obj, a0, ic: get_ic, .. } = p.take()? else { return None };
    let GetLength { dst: n, obj: item } = p.take()? else { return None };
    let JStrictNeq { a, b, .. } = p.take()? else { return None };
    (obj == node && a0 == k && item == k && a == offset && b == n &&
        p.take()? == Mov { dst: node, src: child }).then_some(())?;
    p.jump()?;
    (p.take()? == AddN { dst: pos, a: pos, b: offset }).then_some(())?;
    p.jump()?;
    let JTrue { cond, .. } = p.take()? else { return None };
    (cond == done && p.take()? == LoadTrue(done) &&
        p.take()? == IterClose { iter, flags: 0 }).then_some(())?;

    // Scratch registers may be recycled across groups. In particular the
    // iterator's next result is often reused by both character comparisons.
    let fixed = [node, key, pos, length, empty, keys, array, iter, next, done, k, bound, offset, child];
    let scratch = [value, x, y, math, min, left, size, index, u, v, n];
    (distinct(&fixed) && !scratch.iter().any(|r| fixed.contains(r))).then_some(())?;
    let row = AotEditRow {
        fn_id, pc: pc.try_into().ok()?,
        column: node, limit: key, minimum: length, matrix: pos, previous: empty,
        current: keys_ic, query: next_ic, letter: global_ic, global_ic: min_ic, method_ic: get_ic,
        reserved: [(p.pc()? - pc).try_into().ok()?, 2],
    };
    let omitted = fixed[5..].iter().copied().chain(scratch).collect();
    Some((row, omitted))
}

#[cfg(test)]
mod tests;
