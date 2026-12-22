//! @ref LLP 0037.000#94 — extend one certified edit row back to its band setup.
use crate::abi::AotEditRow;
use ibex_bc::decode::{DecodedInst, DecodedOp::*, decode_all};
use ibex_bc::{ModuleView, Opcode};

impl AotEditRow {
    pub fn is_edit_band(&self) -> bool {
        matches!(self.reserved[1], 3 | 4) && self.reserved[0] != 0
    }

    pub fn is_edit_scan(&self) -> bool {
        self.is_edit_band() && self.reserved[1] == 4
    }

    /// Input is the compiler-certified inner row. Keep its register map
    /// intact for the original header. The compiler separately checks
    /// that no setup temporary except the minimum is live at the exit.
    #[rustfmt::skip]
    pub fn edit_band(&self, view: &ModuleView<'_>) -> Option<(Self, usize)> {
        let meta = view.function_meta(self.fn_id)?;
        let code = view.function_code(&meta)?;
        let ins = decode_all(code).ok()?;
        let top = ins.binary_search_by_key(&(self.pc as usize), |i| i.pc).ok()?;
        let ops = ins.get(top.checked_sub(18)?..)?.first_chunk::<18>()?;
        let op = |i: usize| ops[i].op;

        // On the taken edge op(1) is unreachable. The C guard reads the
        // position, key, width, row and distance directly from these
        // instructions, following two short forward jumps.
        let JLess { a: pos, target, .. } = op(0) else { return None };
        let GetByVal { dst, obj: key, key: index } = op(2) else { return None };
        let Mul { dst: here, a: width, b: row } = op(3) else { return None };
        let Jmp { target: resume } = ins.get(top + 1)?.op else { return None };
        let exit = ins.binary_search_by_key(&resume, |i| i.pc).ok()?;
        let Gt { a: best, b: distance, .. } = ins[exit].op else { return None };
        if self.reserved != [0; 2] || target != ops[2].pc || index != pos ||
            dst != self.letter || here != self.current || best != self.minimum ||
            code[ops[0].pc] != Opcode::JLess8 as u8 ||
            code[ins[top].pc] != Opcode::JLess8 as u8 ||
            code[ins[top + 1].pc] != Opcode::Jmp8 as u8 || exit <= top + 1 ||
            op(4) != (Sub { dst: self.previous, a: here, b: width }) ||
            op(5) != (GetByVal { dst: best, obj: self.matrix, key: here })
        {
            return None;
        }

        // Six consecutive, distinct cache sites. Require the same temporary
        // window for both pairwise calls. No input may be overwritten.
        let GetGlobalById { dst: owner, atom: global, ic } = op(6) else { return None };
        let GetById { dst: method, obj, ic: m, .. } = op(7) else { return None };
        let LoadZero(left) = op(8) else { return None };
        let Sub { dst: right, a, b } = op(9) else { return None };
        let Mov { dst: column, src: first } = op(17) else { return None };
        let GetById { dst: second, obj: receiver, ic: k, .. } = op(13) else { return None };
        if ic.checked_add(5)? != self.method_ic || ic + 4 != self.global_ic ||
            m != ic + 1 || k != ic + 3 ||
            (obj, second, receiver, a, b, column) != (owner, method, owner, row, distance, self.column) ||
            op(10) != (AddI8N { dst: right, src: right, imm: -1 }) ||
            op(11) != (CallThis2 { dst: first, callee: method, this_r: owner, a0: left, a1: right }) ||
            op(12) != (GetGlobalById { dst: owner, atom: global, ic: ic + 2 }) ||
            op(14) != (AddI8N { dst: left, src: width, imm: -1 }) ||
            op(15) != (Add { dst: right, a: row, b: distance }) ||
            op(16) != (CallThis2 { dst: self.limit, callee: method, this_r: owner, a0: left, a1: right })
        {
            return None;
        }
        let regs = [pos, key, width, row, distance, self.matrix, self.query, self.letter, here,
            self.previous, best, owner, method, left, right, first, self.limit, column];
        if regs.iter().enumerate().any(|(i, r)| regs[..i].contains(r)) {
            return None;
        }
        let pc = u32::try_from(ops[0].pc).ok()?;
        let delta = u8::try_from(self.pc - pc).ok()?;
        let dead = [owner, method, left, right, first];
        let tag = if scan(code, &ins, top - 18, exit, &regs, &dead).is_some() { 4 } else { 3 };
        Some((Self { pc, reserved: [delta, tag], ..*self }, resume))
    }
}

// @ref LLP 0037.000#96 — continue at most one row or one real iterator
// step at a time. All branch targets used for C pointer arithmetic are
// verified here. The generic key, rejection and exhaustion edges survive.
#[rustfmt::skip]
fn scan(
    code: &[u8], ins: &[DecodedInst], outer: usize, exit: usize,
    band: &[u8], dead: &[u8],
) -> Option<()> {
    let at = |pc| ins.binary_search_by_key(&pc, |i| i.pc).ok();
    let init = ins.get(outer.checked_sub(3)?..)?.first_chunk::<7>()?;
    let Mov { dst: row, src: base } = init[0].op else { return None };
    let LoadZero(pos) = init[1].op else { return None };
    let GetLength { dst: len, obj: key } = init[2].op else { return None };
    let JLess { a, b, .. } = init[3].op else { return None };
    let GetByVal { obj, .. } = init[5].op else { return None };
    let Mul { b: index, .. } = init[6].op else { return None };
    if (a, b, obj, index) != (pos, len, key, row) { return None; }

    let post = ins.get(exit..)?.first_chunk::<6>()?;
    let Gt { dst: test, .. } = post[0].op else { return None };
    let Jmp { target: check } = post[2].op else { return None };
    if code[post[1].pc] != Opcode::JFalse8 as u8 ||
        code[post[2].pc] != Opcode::Jmp8 as u8 || check <= post[2].pc ||
        post[1].op != (JFalse { cond: test, target: post[3].pc }) ||
        post[3].op != (AddI8N { dst: pos, src: pos, imm: 1 }) ||
        post[4].op != (IncDec { dst: row, old: row, delta: 1 }) ||
        post[5].op != (Jmp { target: init[2].pc })
    {
        return None;
    }
    let [array, jump] = ins.get(at(check)?..)?.first_chunk::<2>()?;
    let JTrue { cond: fast, .. } = array.op else { return None };
    let Jmp { target: repeat } = jump.op else { return None };
    if code[array.pc] != Opcode::JTrue as u8 || code[jump.pc] != Opcode::Jmp as u8 ||
        repeat >= jump.pc { return None; }
    let [arm, step, clear, skip] = ins.get(at(repeat)?..)?.first_chunk::<4>()?;
    let LoadTrue(done) = arm.op else { return None };
    let IterNext { dst: value, iter, next, target: end } = step.op else { return None };
    let Jmp { target: copy } = skip.op else { return None };
    if code[step.pc] != Opcode::IterNext as u8 || end <= step.pc ||
        clear.op != LoadFalse(done) || code[skip.pc] != Opcode::Jmp8 as u8 ||
        copy <= skip.pc { return None; }
    let [save, compare] = ins.get(at(copy)?..)?.first_chunk::<2>()?;
    let JStrictNeq { a, b: sentinel, target } = compare.op else { return None };
    if save.op != (Mov { dst: key, src: value }) || a != key ||
        target <= compare.pc || target != init[0].pc { return None; }

    // The existing proof discards these setup temporaries at the exit.
    // Keep every other new input disjoint, including the cleanup flag.
    let fixed = [base, fast, done, iter, next, sentinel];
    ([len, test, value].iter().all(|r| dead.contains(r)) &&
        fixed.iter().enumerate().all(|(i, r)| !fixed[..i].contains(r) && !band.contains(r)))
        .then_some(())
}

#[cfg(test)]
mod tests;
