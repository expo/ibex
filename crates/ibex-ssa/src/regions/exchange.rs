//! @ref LLP 0037.000#97 — checked exchange of rows in an indexed graph.
//!
//! One loop traverses pairs of directed edges in fixed-width rings. A
//! captured arithmetic predicate decides whether to exchange their rows,
//! relink three pairs and push a pending edge. The predicate's arithmetic
//! comes from the verified body of the live closure.
//! Any unrecognized side branch stays in the VM at a precise loop header.
use crate::{build_inline::profile::Leaf, hir::HirFunction};
use ibex_aot::analyze::{FuncAnalysis, RegSet, analyze_function};
use ibex_bc::{
    ModuleView,
    decode::{
        DecodedOp::{self, *},
        decode_all, distinct_inline_caches,
    },
};

#[derive(Clone, Debug)]
pub(crate) struct Plan {
    pub header: u32,
    pub stride: u32,
    pub views: [u8; 3],
    pub captures: u8,
    pub live: [u8; 8],
    pub method: u8,
    pub writer: u32,
    pub writer_view: u8,
    pub predicate: u32,
    pub space: u16,
    pub formula: Vec<DecodedOp>,
}

const FLAGS: u16 =
    ibex_bc::format::FUNC_FLAG_NON_CONSTRUCTOR | ibex_bc::format::FUNC_FLAG_NO_PROTOTYPE;

fn arithmetic(view: &ModuleView<'_>, id: u32) -> Option<(u16, Vec<DecodedOp>)> {
    let m = view.function_meta(id)?;
    if m.num_params != 8
        || m.flags & !FLAGS != 0
        || m.exc_count != 0
        || m.num_regs > 24
        || m.code_len > 384
    {
        return None;
    }
    let code = decode_all(view.function_code(&m)?).ok()?;
    let [ops @ .., cmp, ret] = code.as_slice() else {
        return None;
    };
    let mut known = [false; 256];
    known[..8].fill(true);
    for inst in ops {
        let r = match inst.op {
            LoadZero(r) => r,
            Add { dst, a, b } | Sub { dst, a, b } | Mul { dst, a, b } | AddN { dst, a, b }
                if known[a as usize] && known[b as usize] =>
            {
                dst
            }
            _ => return None,
        };
        known[r as usize] = true;
    }
    let Lt { dst, a, b } = cmp.op else {
        return None;
    };
    if !known[a as usize] || !known[b as usize] || ret.op != Ret(dst) {
        return None;
    }
    ibex_bc::verify_function(view, id).ok()?;
    Some((m.num_regs, code.iter().map(|i| i.op).collect()))
}

// A register name alone is not a proof. Track the defining version and
// fork this state independently on each conditional path.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Value(u8, u16);
#[derive(Clone)]
struct Cursor<'a> {
    f: &'a FuncAnalysis,
    at: usize,
    versions: [u16; 256],
}
impl Cursor<'_> {
    fn pc(&self) -> Option<usize> {
        Some(self.f.insts.get(self.at)?.pc)
    }
    fn next(&mut self) -> Option<DecodedOp> {
        let op = self.f.insts.get(self.at)?.op;
        self.at += 1;
        Some(op)
    }
    fn forward(&mut self, pc: usize) -> Option<()> {
        let at = *self.f.pc_to_idx.get(&pc)?;
        if at < self.at {
            return None;
        }
        self.at = at;
        Some(())
    }
    fn value(&self, r: u8) -> Value {
        Value(r, self.versions[r as usize])
    }
    fn def(&mut self, r: u8) -> Value {
        self.versions[r as usize] += 1;
        self.value(r)
    }
    fn field(&mut self, owner: Value) -> Option<(Value, u8, u16)> {
        let GetById { obj, dst, atom, ic } = self.next()? else {
            return None;
        };
        (self.value(obj) == owner).then(|| (self.def(dst), ic, atom))
    }
    fn element(&mut self, owner: Value, index: Value) -> Option<Value> {
        let GetByVal { obj, dst, key } = self.next()? else {
            return None;
        };
        ([self.value(obj), self.value(key)] == [owner, index]).then(|| self.def(dst))
    }
    fn store(&mut self, owner: Value, index: Value, v: Value) -> Option<()> {
        let PutByVal { obj, key, val } = self.next()? else {
            return None;
        };
        ([obj, key, val].map(|x| self.value(x)) == [owner, index, v]).then_some(())
    }
    fn constant(&mut self, n: i8) -> Option<Value> {
        let LoadI8 { dst, imm } = self.next()? else {
            return None;
        };
        (imm == n).then(|| self.def(dst))
    }
    fn pair(&mut self, l: Value, r: Value, op: u8) -> Option<Value> {
        let (dst, a, b) = match (op, self.next()?) {
            (b'+', Add { dst, a, b } | AddN { dst, a, b })
            | (b'-', Sub { dst, a, b })
            | (b'%', Mod { dst, a, b })
            | (b'*', Mul { dst, a, b }) => (dst, a, b),
            _ => return None,
        };
        ([self.value(a), self.value(b)] == [l, r]).then(|| self.def(dst))
    }
    fn offset(&mut self, v: Value, k: i8) -> Option<Value> {
        let AddI8N { src, dst, imm } = self.next()? else {
            return None;
        };
        (self.value(src) == v && imm == k).then(|| self.def(dst))
    }
    fn copy(&mut self, v: Value) -> Option<Value> {
        let Mov { src, dst } = self.next()? else {
            return None;
        };
        (self.value(src) == v).then(|| self.def(dst))
    }
    fn neq(&mut self, v: Value, n: i8) -> Option<usize> {
        let JStrictNeqI8 { a, imm, target } = self.next()? else {
            return None;
        };
        (self.value(a) == v && imm == n).then_some(target)
    }
    fn jump(&mut self) -> Option<usize> {
        let Jmp { target } = self.next()? else {
            return None;
        };
        Some(target)
    }
    fn base(&mut self, x: Value, width: i8) -> Option<Value> {
        let n = self.constant(width)?;
        let rem = self.pair(x, n, b'%')?;
        self.pair(x, rem, b'-')
    }
    fn neighbor(&mut self, x: Value, base: Value, width: i8, step: i8) -> Option<Value> {
        let k = self.constant(step)?;
        let y = self.pair(x, k, b'+')?;
        let n = self.constant(width)?;
        let rem = self.pair(y, n, b'%')?;
        self.pair(base, rem, b'+')
    }
    fn check_head(&self, head: [Value; 8], edge: Value, count: Value) -> Option<()> {
        let mut values = head;
        values[0] = edge;
        values[1] = count;
        (values
            .iter()
            .zip(head)
            .all(|(&v, slot)| self.value(slot.0) == v))
        .then_some(())
    }
    fn pop(mut self, head: [Value; 8], result: Value, header: usize) -> Option<()> {
        let count = head[1];
        let nonempty = self.neq(count, 0)?;
        let done = self.jump()?;
        let mut tail = self.clone();
        tail.forward(done)?;
        if tail.next()? != Ret(result.0) || tail.value(result.0) != result {
            return None;
        }
        self.forward(nonempty)?;
        let n = self.offset(count, -1)?;
        let size = self.copy(n)?;
        let edge = self.element(head[5], n)?;
        self.check_head(head, edge, size)?;
        (self.jump()? == header).then_some(())
    }
    fn test(&mut self, fun: Value, xy: Value, rows: [Value; 4]) -> Option<usize> {
        let callee = self.copy(fun)?;
        let LoadUndef(u) = self.next()? else {
            return None;
        };
        let this = self.def(u);
        let mut args = vec![callee, this];
        for row in rows {
            for i in 0..2 {
                let two = self.constant(2)?;
                let index = self.pair(two, row, b'*')?;
                let index = if i == 0 {
                    index
                } else {
                    self.offset(index, 1)?
                };
                args.push(self.element(xy, index)?);
            }
        }
        let Call { dst, base, argc: 8 } = self.next()? else {
            return None;
        };
        for (i, v) in args.into_iter().enumerate() {
            if self.value(base.checked_add(i as u8)?) != v {
                return None;
            }
        }
        let decision = self.def(dst);
        let JFalse { cond, target } = self.next()? else {
            return None;
        };
        (self.value(cond) == decision).then_some(target)
    }
    fn method(&mut self, owner: Value, left: Value, right: Value) -> Option<(u8, u16)> {
        let CallProp2 {
            dst,
            obj,
            a0,
            a1,
            atom,
            ic,
        } = self.next()?
        else {
            return None;
        };
        if [obj, a0, a1].map(|r| self.value(r)) != [owner, left, right] {
            return None;
        }
        self.def(dst);
        Some((ic, atom))
    }
}

pub(crate) fn plan(view: &ModuleView<'_>, h: &HirFunction, captures: &[(u8, u32)]) -> Option<Plan> {
    if h.entry_bc_pc != 0 || h.has_exc_handlers || h.leaf_calls.len() < 3 {
        return None;
    }
    let m = view.function_meta(h.fn_id)?;
    if m.num_params != 1 || m.flags & !FLAGS != 0 || m.exc_count != 0 || m.code_len > 2048 {
        return None;
    }
    let code = view.function_code(&m)?;
    if !distinct_inline_caches(code, &decode_all(code).ok()?) {
        return None;
    }
    let f = analyze_function(view, h.fn_id).ok()?;
    let mut c = Cursor {
        f: &f,
        at: 0,
        versions: [0; 256],
    };
    let a = c.value(0);
    let LoadThis(receiver) = c.next()? else {
        return None;
    };
    let owner = c.def(receiver);
    let GetUpvals {
        dst,
        start,
        count: 2,
    } = c.next()?
    else {
        return None;
    };
    let stack = c.def(dst);
    let fun = c.def(dst.checked_add(1)?);
    let RequireObject { src } = c.next()? else {
        return None;
    };
    if c.value(src) != owner {
        return None;
    }
    let (rows, rows_ic, _) = c.field(owner)?;
    let (links, links_ic, _) = c.field(owner)?;
    let (coords, coords_ic, _) = c.field(owner)?;
    let LoadZero(z) = c.next()? else { return None };
    let count = c.def(z);
    let header = c.pc()?;
    let head = [a, count, rows, links, coords, stack, fun, owner];
    c.check_head(head, a, count)?;
    let mut live = RegSet::EMPTY;
    for v in head {
        live.insert(v.0)
    }
    // Includes any cold side path that a later iteration can take.
    if f.live_in_at_pc(header) != live {
        return None;
    }

    let b = c.element(links, a)?;
    let LoadI8 {
        imm: width @ 3..=32,
        ..
    } = f.insts.get(c.at)?.op
    else {
        return None;
    };
    let a0 = c.base(a, width)?;
    let ar = c.neighbor(a, a0, width, width - 1)?;
    let linked = c.neq(b, -1)?;
    c.clone().pop(head, ar, header)?;
    c.forward(linked)?;
    let b0 = c.base(b, width)?;
    let al = c.neighbor(a, a0, width, 1)?;
    let bl = c.neighbor(b, b0, width, width - 1)?;
    let indices = [
        c.element(rows, ar)?,
        c.element(rows, a)?,
        c.element(rows, al)?,
        c.element(rows, bl)?,
    ];
    let no = c.test(fun, coords, indices)?;
    let mut rejected = c.clone();
    rejected.forward(no)?;
    rejected.pop(head, ar, header)?;

    c.store(rows, a, indices[3])?;
    c.store(rows, b, indices[0])?;
    let next = c.element(links, bl)?;
    // On the cold boundary path the VM must see both original rows.
    // Stage these writes until all remaining reads have been checked.
    let join = c.neq(next, -1)?;
    c.forward(join)?;
    let write_site = c.pc()?;
    let (method, atom) = c.method(owner, a, next)?;
    let (callee, _, key) = c.field(owner)?;
    let second = c.element(links, ar)?;
    let CallThis2 {
        dst,
        callee: target,
        this_r,
        a0: x,
        a1: y,
    } = c.next()?
    else {
        return None;
    };
    if atom != key || [target, this_r, x, y].map(|r| c.value(r)) != [callee, owner, b, second] {
        return None;
    }
    c.def(dst);
    if c.method(owner, ar, bl)?.1 != atom {
        return None;
    }
    let br = c.neighbor(b, b0, width, 1)?;
    let GetLength { dst, obj } = c.next()? else {
        return None;
    };
    if c.value(obj) != stack {
        return None;
    }
    let len = c.def(dst);
    let JLess { a: x, b: y, target } = c.next()? else {
        return None;
    };
    if [c.value(x), c.value(y)] != [count, len] {
        return None;
    }
    let skip = c.jump()?;
    c.check_head(head, a, count)?;
    c.forward(target)?;
    let prior = c.copy(count)?;
    let size = c.offset(prior, 1)?;
    c.store(stack, prior, br)?;
    c.check_head(head, a, size)?;
    if c.pc()? != skip {
        return None;
    }
    let end = c.jump()?;
    c.forward(end)?;
    if c.jump()? != header {
        return None;
    }

    let &(_, writer, Leaf::Stores(stores)) = h
        .leaf_calls
        .iter()
        .find(|&&(v, _, _)| h.inst(v).bc_pc as usize == write_site)?
    else {
        return None;
    };
    if stores.skip_reverse != Some(-1) {
        return None;
    }
    let writer_regs = view.function_meta(writer)?.num_regs;
    // Capture prediction is optional. The machine entry checks the live
    // function and module, even if there is a unique numeric candidate.
    let capture = start.checked_add(1)?;
    let (predicate, (regs, formula)) =
        if let Some(&(_, id)) = captures.iter().find(|(i, _)| *i == capture) {
            (id, arithmetic(view, id)?)
        } else {
            let mut all =
                (0..view.header.num_functions).filter_map(|id| Some((id, arithmetic(view, id)?)));
            let only = all.next()?;
            if all.next().is_some() {
                return None;
            }
            only
        };
    for id in [writer, predicate] {
        id.checked_mul(crate::abi::SIZE_FUNC_EXEC_META as u32)?;
    }
    Some(Plan {
        header: header as u32,
        stride: width as u32,
        views: [rows_ic, links_ic, coords_ic],
        captures: start,
        live: head.map(|v| v.0),
        method,
        writer,
        writer_view: stores.ic,
        predicate,
        space: writer_regs.max(regs),
        formula,
    })
}

#[cfg(test)]
mod tests;
