//! Instruction lowering for speculative regions: values, property access, stores, `new`.
//!
//! @ref LLP 0033#4-the-region-compiler — instruction lowering

use super::*;

impl<'m> Gen<'m> {
    // ---------------------------------------------------------------- instruction lowering

    /// Lower one instruction; returns `false` if control does not fall through.
    pub(super) fn lower(&mut self, f: &mut Frame, fa: &'m FuncAnalysis, idx: usize, st: &mut [Ty], clone: Option<u32>) -> bool {
        let inst = &fa.insts[idx];
        let pc = inst.pc;
        let next_pc = pc + inst.len;
        let _ = next_pc;
        self.cur_pc = (f.key, pc);
        if !matches!(inst.op, DecodedOp::PutById { .. }) {
            self.flush_mark();
        }
        match inst.op {
            DecodedOp::Ret(r) => {
                let (e, t) = self.rd(f, st, r);
                let th = st[f.this_slot as usize].clone();
                self.ret(f, &e, t, clone, th);
                return false;
            }
            DecodedOp::RetUndef => {
                let th = st[f.this_slot as usize].clone();
                self.ret(f, "", Ty::Undef, clone, th);
                return false;
            }
            DecodedOp::Mov { dst, src } => self.mov(f, st, dst, src),
            DecodedOp::LoadUndef(d) => st[d as usize] = Ty::Undef,
            DecodedOp::LoadNull(d) => st[d as usize] = Ty::Null,
            DecodedOp::LoadTrue(d) => self.set_reg(f, st, d, "1", Ty::Bool),
            DecodedOp::LoadFalse(d) => self.set_reg(f, st, d, "0", Ty::Bool),
            DecodedOp::LoadZero(d) => self.set_reg(f, st, d, "0.0", Ty::Num),
            DecodedOp::LoadI8 { dst, imm } => self.set_reg(f, st, dst, &format!("{imm}.0"), Ty::Num),
            DecodedOp::LoadI32 { dst, imm } => self.set_reg(f, st, dst, &format!("{imm}.0"), Ty::Num),
            DecodedOp::LoadConstF64 { dst, idx } => {
                let bits = self.view.const_f64(idx).map_or(0x7ff8_0000_0000_0000, f64::to_bits);
                self.set_reg(f, st, dst, &format!("u64_to_f64(UINT64_C(0x{bits:016x}))"), Ty::Num);
            }
            DecodedOp::LoadStr { dst, sid } => st[dst as usize] = Ty::Str(sid),
            DecodedOp::LoadThis(d) => {
                if matches!(st[f.this_slot as usize], Ty::Undef | Ty::Null) {
                    self.bail();
                    return false;
                }
                self.mov(f, st, d, f.this_slot);
            }
            DecodedOp::LoadGlobal(d) => {
                self.set_reg(f, st, d, "(PTAG_OBJECT | (uint64_t)cx->vm->global_obj)", Ty::Heap(Hint::None));
            }
            DecodedOp::Add { dst, a, b }
            | DecodedOp::AddN { dst, a, b }
            | DecodedOp::Sub { dst, a, b }
            | DecodedOp::SubN { dst, a, b }
            | DecodedOp::Mul { dst, a, b }
            | DecodedOp::MulN { dst, a, b }
            | DecodedOp::Div { dst, a, b }
            | DecodedOp::DivN { dst, a, b }
            | DecodedOp::Mod { dst, a, b } => {
                let (ea, ta) = self.rd(f, st, a);
                let (eb, tb) = self.rd(f, st, b);
                if matches!(inst.op, DecodedOp::Add { .. }) && (matches!(ta, Ty::Str(_)) || matches!(tb, Ty::Str(_))) {
                    self.bail();
                    return false;
                }
                let x = self.num(&ea, &ta);
                let y = self.num(&eb, &tb);
                let e = match inst.op {
                    DecodedOp::Add { .. } | DecodedOp::AddN { .. } => format!("{x} + {y}"),
                    DecodedOp::Sub { .. } | DecodedOp::SubN { .. } => format!("{x} - {y}"),
                    DecodedOp::Mul { .. } | DecodedOp::MulN { .. } => format!("{x} * {y}"),
                    DecodedOp::Div { .. } | DecodedOp::DivN { .. } => format!("{x} / {y}"),
                    _ => format!("fmod({x}, {y})"),
                };
                self.set_reg(f, st, dst, &e, Ty::Num);
            }
            DecodedOp::AddI8N { dst, src, imm } => {
                let (e, t) = self.rd(f, st, src);
                let x = self.num(&e, &t);
                self.set_reg(f, st, dst, &format!("{x} + {imm}.0"), Ty::Num);
            }
            DecodedOp::Neg { dst, src } => {
                let (e, t) = self.rd(f, st, src);
                let x = self.num(&e, &t);
                self.set_reg(f, st, dst, &format!("-({x})"), Ty::Num);
            }
            DecodedOp::ShrI8 { dst, src, imm } => {
                let (e, t) = self.rd(f, st, src);
                let x = self.num(&e, &t);
                self.set_reg(f, st, dst, &format!("(double)(js_to_i32({x}) >> {})", imm & 31), Ty::Num);
            }
            DecodedOp::Lt { dst, a, b } | DecodedOp::Le { dst, a, b } | DecodedOp::Gt { dst, a, b } | DecodedOp::Ge { dst, a, b } => {
                let (ea, ta) = self.rd(f, st, a);
                let (eb, tb) = self.rd(f, st, b);
                let x = self.num(&ea, &ta);
                let y = self.num(&eb, &tb);
                let op = match inst.op {
                    DecodedOp::Lt { .. } => "<",
                    DecodedOp::Le { .. } => "<=",
                    DecodedOp::Gt { .. } => ">",
                    _ => ">=",
                };
                self.set_reg(f, st, dst, &format!("({x} {op} {y})"), Ty::Bool);
            }
            DecodedOp::Eq { dst, a, b } | DecodedOp::Neq { dst, a, b } | DecodedOp::StrictEq { dst, a, b } | DecodedOp::StrictNeq { dst, a, b } => {
                let loose = matches!(inst.op, DecodedOp::Eq { .. } | DecodedOp::Neq { .. });
                let neg = matches!(inst.op, DecodedOp::Neq { .. } | DecodedOp::StrictNeq { .. });
                let Some(c) = self.equality(f, st, a, b, loose) else { return false };
                let e = if neg { format!("!({c})") } else { c };
                self.set_reg(f, st, dst, &e, Ty::Bool);
            }
            DecodedOp::Not { dst, src } => {
                let (e, t) = self.rd(f, st, src);
                let c = self.truthy(&e, &t);
                self.set_reg(f, st, dst, &format!("!({c})"), Ty::Bool);
            }
            DecodedOp::Jmp { target } | DecodedOp::Jmp32 { target } => {
                self.jump(f, pc, target, st);
                return false;
            }
            DecodedOp::JTrue { cond, target } | DecodedOp::JFalse { cond, target } => {
                let (e, t) = self.rd(f, st, cond);
                let c = self.truthy(&e, &t);
                let c = if matches!(inst.op, DecodedOp::JFalse { .. }) { format!("!({c})") } else { c };
                self.cond_jump(f, pc, &c, target, st);
            }
            DecodedOp::JLess { a, b, target } | DecodedOp::JLessN { a, b, target } | DecodedOp::JLeN { a, b, target } => {
                let (ea, ta) = self.rd(f, st, a);
                let (eb, tb) = self.rd(f, st, b);
                let x = self.num(&ea, &ta);
                let y = self.num(&eb, &tb);
                let op = if matches!(inst.op, DecodedOp::JLeN { .. }) { "<=" } else { "<" };
                self.cond_jump(f, pc, &format!("{x} {op} {y}"), target, st);
            }
            DecodedOp::IncAndJLessN { ra, rb, target } => {
                let (ea, ta) = self.rd(f, st, ra);
                let x = self.num(&ea, &ta);
                self.set_reg(f, st, ra, &format!("{x} + 1.0"), Ty::Num);
                let (ea, _) = self.rd(f, st, ra);
                let (eb, tb) = self.rd(f, st, rb);
                let y = self.num(&eb, &tb);
                self.cond_jump(f, pc, &format!("{ea} < {y}"), target, st);
            }
            DecodedOp::JTypeOf { src, tag, target } => {
                let (e, t) = self.rd(f, st, src);
                let idx = match t {
                    Ty::Num => Some(3u32),
                    Ty::Bool => Some(2),
                    Ty::Undef => Some(0),
                    Ty::Null => Some(9),
                    Ty::Str(_) => Some(4),
                    Ty::Arena(..) | Ty::Local(..) | Ty::Args(_) => Some(1),
                    _ => None,
                };
                let c = match idx {
                    Some(i) => {
                        let tg = u32::from(tag) & 0x7f;
                        let hit = if tg == 8 { i == 1 || i == 7 } else if tg == 1 { i == 1 || i == 9 } else { i == tg };
                        (if hit ^ (tag >> 7 != 0) { "1" } else { "0" }).to_string()
                    }
                    // A region object (an arena value) is an object.
                    None if t.may_be_arena() => {
                        let tg = u32::from(tag) & 0x7f;
                        let obj = u8::from((tg == 8 || tg == 1) ^ (tag >> 7 != 0));
                        format!("(SPEC_IS_ARENA({e}) ? {obj} : inline_typeof_matches(cx->vm, cx->cage, {e}, {tag}u))")
                    }
                    None => format!("inline_typeof_matches(cx->vm, cx->cage, {e}, {tag}u)"),
                };
                if c == "1" {
                    self.jump(f, pc, target, st);
                    return false;
                }
                if c != "0" {
                    self.cond_jump(f, pc, &c, target, st);
                }
            }
            DecodedOp::JStrictEq { a, b, target } | DecodedOp::JStrictNeq { a, b, target } => {
                let Some(c) = self.equality(f, st, a, b, false) else { return false };
                let c = if matches!(inst.op, DecodedOp::JStrictNeq { .. }) { format!("!({c})") } else { c };
                self.cond_jump(f, pc, &c, target, st);
            }
            DecodedOp::GetGlobalById { dst, atom, .. } => {
                let n = self.path(None, u32::from(atom));
                let e = self.path_val(n);
                // A global the region writes holds whatever was written, not the model's value.
                let (e, h) = match self.gshadow.iter().position(|g| g.0 == n) {
                    Some(k) => {
                        let r = self.fresh(Store::V);
                        self.emit(&format!("{r} = (cx->gdirty & {}u) ? cx->gval[{k}] : {e};", 1u32 << k));
                        (r, Hint::None)
                    }
                    None => (e, Hint::Path(n)),
                };
                self.set_reg(f, st, dst, &e, Ty::Heap(h));
            }
            DecodedOp::PutGlobalById { val, atom, .. } => {
                let n = self.path(None, u32::from(atom));
                let Some(k) = self.gshadow.iter().position(|g| g.0 == n).or_else(|| {
                    (self.gshadow.len() < 16).then(|| {
                        self.gshadow.push((n, u32::from(atom)));
                        self.unstable = true;
                        self.gshadow.len() - 1
                    })
                }) else {
                    self.bail();
                    return false;
                };
                let (ve, vt) = self.rd(f, st, val);
                let Some(v) = self.heap_val(&ve, &vt) else { return false };
                // Cached paths below this global may now be stale.
                self.reuse[self.cur_clone as usize].writes = true;
                self.emit(&format!("cx->gval[{k}] = {v}; cx->gdirty |= {}u;", 1u32 << k));
                self.invalidate_paths(Some(n), None);
            }
            DecodedOp::GetById { dst, obj, atom, ic } => {
                let Some((e, t)) = self.get_by_id(f, st, obj, u32::from(atom), ic) else { return false };
                self.set_reg(f, st, dst, &e, t);
            }
            DecodedOp::PutById { obj, val, atom, ic } => {
                if !self.put_by_id(f, st, obj, val, u32::from(atom), ic) {
                    return false;
                }
            }
            DecodedOp::GetLength { dst, obj } => {
                let (e, t) = self.rd(f, st, obj);
                if !matches!(t, Ty::Heap(_)) {
                    self.bail();
                    return false;
                }
                let r = self.fresh(Store::D);
                if let Ty::Heap(Hint::Inv(pn)) = t {
                    // An invariant array keeps its length: read it once per C function call.
                    let n = self.inv_node(self.cur_clone, pn, u32::MAX - 3);
                    let (q, k) = (format!("D{n}"), format!("J{n}"));
                    self.vars.insert((q.clone(), "double"));
                    self.local_keys.insert(k.clone());
                    self.emit(&format!("if (__builtin_expect(!{k}, 0)) {{ if (__builtin_expect(!sr_size(cx, {e}, &{q}), 0)) SPEC_BAIL; {k} = 1; }} {r} = {q};"));
                } else {
                    self.emit(&format!("if (__builtin_expect(!sr_size(cx, {e}, &{r}), 0)) SPEC_BAIL;"));
                }
                self.set_reg(f, st, dst, &r, Ty::Num);
            }
            DecodedOp::GetByVal { .. } | DecodedOp::GetByIdx { .. } => {
                let (dst, obj, (ke, kt)) = match inst.op {
                    DecodedOp::GetByVal { dst, obj, key } => (dst, obj, self.rd(f, st, key)),
                    DecodedOp::GetByIdx { dst, obj, idx } => (dst, obj, (format!("{idx}.0"), Ty::Num)),
                    _ => unreachable!(),
                };
                let (e, t) = self.rd(f, st, obj);
                if !matches!(t, Ty::Heap(_)) {
                    self.bail();
                    return false;
                }
                if kt == Ty::Num {
                    let r = self.fresh(Store::V);
                    // Heap arrays do not change inside a region either: memoize by (array, index).
                    let m = self.memo();
                    if self.snaps_on() {
                        // Elements may be scene objects: convert them to snapshots (LLP 0033 §5).
                        self.emit(&format!("if (__builtin_expect(!{}_idx_snap(cx, {e}, {ke}, {m}u, &{r}), 0)) SPEC_BAIL;", self.prefix));
                        self.set_reg(f, st, dst, &r, Ty::Val);
                        return true;
                    }
                    self.emit(&format!("if (__builtin_expect(!spec_get_idx_memo(cx, {e}, {ke}, {m}u, &{r}), 0)) SPEC_BAIL;"));
                    self.set_reg(f, st, dst, &r, Ty::Heap(Hint::None));
                    return true;
                }
                let Some(kv) = self.val(&ke, &kt) else {
                    self.bail();
                    return false;
                };
                if kt.may_be_arena() {
                    self.emit(&format!("if (SPEC_IS_ARENA({kv})) SPEC_BAIL;"));
                }
                let r = self.fresh(Store::V);
                self.reuse[self.cur_clone as usize].opaque = true;
                self.emit(&format!("if (__builtin_expect(!ibex_aot_compact_get_by_val(cx->vm, cx->cage, {e}, {kv}, &{r}), 0)) SPEC_BAIL;"));
                self.set_reg(f, st, dst, &r, Ty::Heap(Hint::None));
            }
            DecodedOp::NewRestArray { dst, start } => {
                if start != 0 || !f.inline_ret {
                    self.bail();
                    return false;
                }
                st[dst as usize] = Ty::Args(f.key);
            }
            DecodedOp::CallBuiltin { dst, bid: 502, base, argc: 1 } if matches!(st[base as usize], Ty::Args(_)) => {
                st[dst as usize] = st[base as usize].clone();
            }
            DecodedOp::Construct { dst, base, argc } => {
                let args: Vec<(String, Ty)> = (0..argc).map(|k| self.rd(f, st, base + 2 + k)).collect();
                let Some((e, t)) = self.construct(f, pc, st, base, &args) else { return false };
                self.clone_allocs.insert(self.cur_clone);
                self.set_reg(f, st, dst, &e, t);
            }
            DecodedOp::Throw(_) | DecodedOp::ThrowError { .. } => {
                self.bail();
                return false;
            }
            op => {
                if let Some(r) = self.lower_call(f, pc, st, op) {
                    return r;
                }
                if matches!(op, DecodedOp::PutGlobalById { .. } | DecodedOp::PutByVal { .. } | DecodedOp::DefineOwn { .. }) {
                    f.effect_bails += 1;
                }
                self.bail();
                return false;
            }
        }
        true
    }

    pub(super) fn equality(&mut self, f: &Frame, st: &[Ty], a: u8, b: u8, loose: bool) -> Option<String> {
        let (ea, ta) = self.rd(f, st, a);
        let (eb, tb) = self.rd(f, st, b);
        if ta == Ty::Num && tb == Ty::Num {
            return Some(format!("({ea} == {eb})"));
        }
        if matches!(ta, Ty::Str(_)) || matches!(tb, Ty::Str(_)) {
            self.bail();
            return None;
        }
        if (ta == Ty::Num || tb == Ty::Num) && !loose {
            // A number is strictly equal only to a number of the same value.
            let (Some(x), Some(y)) = (self.val(&ea, &ta), self.val(&eb, &tb)) else {
                self.bail();
                return None;
            };
            let r = self.fresh(Store::B);
            self.emit(&format!("if (__builtin_expect(!spec_seq({x}, {y}, &{r}), 0)) SPEC_BAIL;"));
            return Some(r);
        }
        if ta == Ty::Num || tb == Ty::Num {
            self.bail();
            return None;
        }
        let (Some(x), Some(y)) = (self.val(&ea, &ta), self.val(&eb, &tb)) else {
            self.bail();
            return None;
        };
        let r = self.fresh(Store::B);
        if loose {
            self.emit(&format!("if (__builtin_expect(!spec_eqv({x}, {y}, 1, &{r}), 0)) SPEC_BAIL;"));
        } else {
            self.emit(&format!("if (__builtin_expect(!spec_seq({x}, {y}, &{r}), 0)) SPEC_BAIL;"));
        }
        if self.snaps_on() && ta.may_be_arena() | tb.may_be_arena() && !matches!(ta, Ty::Undef | Ty::Null) && !matches!(tb, Ty::Undef | Ty::Null) {
            // A snapshot is its heap origin to the program (one snapshot per object).
            self.emit(&format!("if (!{r}) {r} = spec_snap_same(cx, {x}, {y});"));
        }
        Some(r)
    }

    /// `(e, t)` as a NaN-boxed heap value, bailing at run time on region objects.
    pub(super) fn heap_val(&mut self, e: &str, t: &Ty) -> Option<String> {
        let Some(v) = self.val(e, t) else {
            self.bail();
            return None;
        };
        if matches!(t, Ty::Arena(c, ..) if !self.snaps.cls.contains_key(c)) {
            self.bail();
            return None;
        }
        if t.may_be_arena() {
            // A snapshot is written as its heap origin; region objects cannot be.
            let v = self.canon(v, t);
            self.emit(&format!("if (SPEC_IS_ARENA({v})) SPEC_BAIL;"));
            return Some(v);
        }
        Some(v)
    }

    /// Node `n` (and its ancestors) is relied on by an inlining decision.
    pub(crate) fn note_eager(&mut self, mut n: u32) {
        loop {
            if !self.eager.contains(&n) {
                self.unstable = true;
            }
            self.eager_next.insert(n);
            match self.paths[n as usize].parent {
                Some(p) => n = p,
                None => break,
            }
        }
    }

    pub(crate) fn path_val(&mut self, n: u32) -> String {
        if self.eager.contains(&n) && self.inval_clones.is_empty() {
            // Filled once at this C function's entry.
            self.fn_eager.insert(n);
            return format!("cx->pv[{n}]");
        }
        if self.local_paths {
            // @ref LLP 0033#4-the-region-compiler — read the shared memo
            // only after its guard succeeds, including on cold branches.
            self.emit(&format!(
                "if (__builtin_expect(!cx->pok[{n}], 0)) {{ uint64_t _v; if (!{}_sp{n}(cx, &_v)) SPEC_BAIL; }}",
                self.prefix
            ));
            return format!("cx->pv[{n}]");
        }
        let r = self.fresh(Store::V);
        self.emit(&format!(
            "if (__builtin_expect(cx->pok[{n}], 1)) {r} = cx->pv[{n}]; else if (!{}_sp{n}(cx, &{r})) SPEC_BAIL;",
            self.prefix
        ));
        r
    }

    /// Drop cached paths a deferred write may have changed (only if any path can see it).
    pub(super) fn invalidate_paths(&mut self, global_node: Option<u32>, atom: Option<u32>) {
        let hit = self.paths.iter().any(|p| {
            global_node.is_some_and(|g| p.parent == Some(g)) || atom.is_some_and(|a| self.model.canon(p.atom) == a)
        });
        if hit {
            self.emit("memset(cx->pok, 0, sizeof cx->pok);");
            self.inval_here = true;
        }
    }

    /// A fresh heap read memo site: the heap is invariant during a region, so reads are memoized
    /// per site by object for the whole region invocation.
    /// @ref LLP 0033#3-pure-regions-bail-by-re-execution — memo valid for one entry's epoch
    pub(super) fn memo(&mut self) -> u32 {
        self.memos += 1;
        self.memos - 1
    }

    /// The callee of a heap receiver's method call, as a function id memoized per receiver
    /// (`pre_fid`) instead of the function value; `None` if the receiver is not such a value.
    pub(crate) fn method_fid(&mut self, f: &Frame, st: &[Ty], obj: u8, atom: u32, ic: u8) -> Option<(String, Ty)> {
        let ca = self.model.canon(atom);
        if !matches!(st[obj as usize], Ty::Heap(Hint::None | Hint::Key(_) | Hint::Inv(_))) || self.hshadow.iter().any(|h| h.0 == ca) {
            return None;
        }
        let (oe, _) = self.rd(f, st, obj);
        let (fid, m) = (self.fresh(Store::V), self.memo());
        self.ics_used.insert(f.fn_id);
        self.emit(&format!("if (__builtin_expect(!spec_fid_memo(cx, {oe}, {atom}u, &I{}[{ic}u], {m}u, &{fid}), 0)) SPEC_BAIL;", f.fn_id));
        self.pre_fid = Some(fid);
        Some((String::new(), Ty::Heap(Hint::Key(atom))))
    }

    pub(crate) fn get_by_id(&mut self, f: &Frame, st: &[Ty], obj: u8, atom: u32, ic: u8) -> Option<(String, Ty)> {
        let (e, t) = self.rd(f, st, obj);
        self.ics_used.insert(f.fn_id);
        let ca = self.model.canon(atom);
        if matches!(t, Ty::Heap(_)) && self.gshadow.iter().any(|g| self.model.canon(g.1) == ca) {
            self.emit(&format!("if ({e} == (PTAG_OBJECT | (uint64_t)cx->vm->global_obj)) SPEC_BAIL;"));
        }
        if let (Some(k), Ty::Heap(_)) = (self.hshadow.iter().position(|h| h.0 == ca), &t) {
            // The region may have written this property of this very object.
            let r = self.fresh(Store::V);
            let b = 1u32 << k;
            self.emit(&format!("if ((cx->hset & {b}u) && cx->hobj[{k}] == {e}) {r} = cx->hval[{k}]; else"));
            self.emit(&format!(
                "if (__builtin_expect(!sr_site(cx, {e}, {atom}u, &I{}[{ic}u], &{r}), 0)) SPEC_BAIL;",
                f.fn_id
            ));
            return Some((r, Ty::Heap(Hint::None)));
        }
        match t {
            Ty::Heap(Hint::Path(p)) => {
                let n = self.path(Some(p), atom);
                let v = self.path_val(n);
                Some((v, Ty::Heap(Hint::Path(n))))
            }
            Ty::Arena(cls, present, _) => Some(self.arena_get(&e, cls, present, atom)),
            Ty::Local(site, cls, present) => Some(self.local_get(site, cls, present, atom)),
            Ty::Heap(Hint::Inv(pn)) => {
                // The heap does not change inside a region: load once per C function call.
                let n = self.inv_node(self.cur_clone, pn, ca);
                let (q, k) = (format!("Q{n}"), format!("J{n}"));
                self.vars.insert((q.clone(), "uint64_t"));
                self.local_keys.insert(k.clone());
                let m = self.memo();
                let snap = self.snap_atom(atom);
                let get = if snap { format!("{}_get_snap", self.prefix) } else { "spec_get_memo".into() };
                self.emit(&format!(
                    "if (__builtin_expect(!{k}, 0)) {{ if (__builtin_expect(!{get}(cx, {e}, {atom}u, &I{}[{ic}u], {m}u, &{q}), 0)) SPEC_BAIL; {k} = 1; }}",
                    f.fn_id
                ));
                Some((q, if snap { Ty::Val } else { Ty::Heap(Hint::Inv(n)) }))
            }
            Ty::Heap(_) => {
                let r = self.fresh(Store::V);
                let m = self.memo();
                let snap = self.snap_atom(atom);
                let get = if snap { format!("{}_get_snap", self.prefix) } else { "spec_get_memo".into() };
                self.emit(&format!("if (__builtin_expect(!{get}(cx, {e}, {atom}u, &I{}[{ic}u], {m}u, &{r}), 0)) SPEC_BAIL;", f.fn_id));
                self.ics_used.insert(f.fn_id);
                Some((r, if snap { Ty::Val } else { Ty::Heap(Hint::Key(atom)) }))
            }
            Ty::Val => {
                // Region object of any class, or a heap value: one shared helper per name.
                let ca = self.model.canon(atom);
                for cls in 0..self.classes.len() as u32 {
                    let proto = self.classes[cls as usize].proto_node;
                    self.path(Some(proto), atom);
                }
                self.vget_atoms.insert(ca);
                self.ics_used.insert(f.fn_id);
                self.field_reads += 1;
                let r = self.fresh(Store::V);
                let m = self.memo();
                // Classes with this field are read inline (a snapshot class has the fields its
                // builder required); the rest dispatch out of line.
                let owners: Vec<(u32, usize)> =
                    (0..self.classes.len() as u32).filter_map(|c| self.field_of(c, ca).map(|fi| (c, fi))).collect();
                if let Some(k) = self.hshadow.iter().position(|h| h.0 == ca) {
                    // The region may have written this property of this heap object.
                    self.emit(&format!("if ((cx->hset & {}u) && cx->hobj[{k}] == {e}) {r} = cx->hval[{k}]; else", 1u32 << k));
                }
                let mut fast = String::new();
                if owners.len() <= 6 {
                    let c = self.fresh(Store::B);
                    let _ = write!(fast, "{{ {c} = (int)spec_cls(cx, {e}); ");
                    for &(cls, fi) in &owners {
                        let bit = 1u64 << fi;
                        let sure = !self.snaps.ctor.contains(&cls) && self.snaps.cls.get(&cls).is_some_and(|req| req & bit != 0);
                        let pres = if sure { String::new() } else { format!(" && (spec_present(cx, {e}) & {bit}u)") };
                        let _ = write!(fast, "if ({c} == {cls}{pres}) {r} = spec_ld(cx, {e}, {fi}u); else ");
                    }
                }
                let get = if self.snap_atom(atom) { format!("{}_get_snap", self.prefix) } else { "spec_get_memo".into() };
                let close = if fast.is_empty() { "" } else { " }" };
                self.emit(&format!(
                    "if (SPEC_IS_ARENA({e})) {fast}{{ if (__builtin_expect(!{}_vget{ca}(cx, {e}, {atom}u, &I{}[{ic}u], &{r}), 0)) SPEC_BAIL; }}{close} else if (__builtin_expect(!{get}(cx, {e}, {atom}u, &I{}[{ic}u], {m}u, &{r}), 0)) SPEC_BAIL;",
                    self.prefix, f.fn_id, f.fn_id
                ));
                // A field every owning snapshot class requires as a number or boolean is read
                // as one (anything else re-executes generically).
                let sure = |g: &Self, c: u32, fi: usize| !g.snaps.ctor.contains(&c) && g.snaps.cls.get(&c).is_some_and(|req| req & (1 << fi) != 0);
                let tys: Vec<Store> = owners.iter().map(|&(c, fi)| if sure(self, c, fi) { self.field_ty(c, fi).store() } else { Store::None }).collect();
                if owners.len() <= 6 && tys.iter().all(|t| Some(t) == tys.first()) && let Some(&s @ (Store::D | Store::B)) = tys.first() {
                    let x = self.fresh(s);
                    if s == Store::D {
                        self.emit(&format!("if (__builtin_expect({r} >= FIRST_TAG_BITS, 0)) SPEC_BAIL; {x} = u64_to_f64({r});"));
                        return Some((x, Ty::Num));
                    }
                    self.emit(&format!("if (__builtin_expect({r} != ETAG_TRUE && {r} != ETAG_FALSE, 0)) SPEC_BAIL; {x} = (int)({r} & 1u);"));
                    return Some((x, Ty::Bool));
                }
                // Methods read from scene objects keep their name for call candidates.
                Some((r, if self.reads_heap(atom) { Ty::Heap(Hint::Key(atom)) } else { Ty::Val }))
            }
            _ => {
                self.bail();
                None
            }
        }
    }

    pub(super) fn local_get(&mut self, site: u32, cls: u32, present: u64, atom: u32) -> (String, Ty) {
        let proto = self.classes[cls as usize].proto_node;
        let pn = self.path(Some(proto), atom);
        let Some(fi) = self.field_index(cls, atom) else {
            let v = self.path_val(pn);
            if self.may_og.contains(&site) {
                return self.origin_get(site, atom, &v);
            }
            return (v, Ty::Heap(Hint::Path(pn)));
        };
        let ft = self.local_fty(site, fi);
        if let Ty::Local(ns, vc, p) = ft {
            return self.nest_read(site, cls, fi, present, (ns, vc, p));
        }
        if ft == Ty::Bot {
            // Not stored (yet): the prototype default. A later store in this pass re-runs it.
            let v = self.path_val(pn);
            self.read_absent.insert((site, fi));
            return (v, Ty::Heap(Hint::Path(pn)));
        }
        let fv = var(site, &format!("f{fi}"), ft.store());
        self.decl(&fv.replace('x', "L"), ft.store());
        let fv = fv.replace('x', "L");
        if present & (1u64 << fi) != 0 {
            return (fv, ft);
        }
        if let Some(r) = self.default_typed(&format!("(L{site}_pr & {}u)", 1u64 << fi), &fv, &ft, pn) {
            return (r, ft);
        }
        let pv = self.path_val(pn);
        let rt = ft.join(&Ty::Heap(Hint::None));
        let Some(fe) = conv(&fv, &ft, &rt) else {
            self.bail();
            return (String::new(), Ty::Val);
        };
        let r = self.fresh(rt.store());
        self.emit(&format!("{r} = (L{site}_pr & {}u) ? {fe} : {pv};", 1u64 << fi));
        (r, rt)
    }

    pub(super) fn arena_get(&mut self, e: &str, cls: u32, present: u64, atom: u32) -> (String, Ty) {
        let proto = self.classes[cls as usize].proto_node;
        let pn = self.path(Some(proto), atom);
        let Some(fi) = self.field_index(cls, atom) else {
            let v = self.path_val(pn);
            return (v, Ty::Heap(Hint::Path(pn)));
        };
        self.field_reads += 1;
        let ft = self.field_ty(cls, fi);
        let ft = if ft == Ty::Bot { Ty::Val } else { ft };
        let load = format!("spec_ld(cx, {e}, {fi}u)");
        let typed = |t: &Ty| match t {
            Ty::Num => format!("u64_to_f64({load})"),
            Ty::Bool => format!("(int)({load} & 1u)"),
            _ => load.clone(),
        };
        if present & (1u64 << fi) != 0 {
            let s = ft.store();
            if s == Store::None {
                return (String::new(), ft);
            }
            let r = self.fresh(s);
            let te = typed(&ft);
            self.emit(&format!("{r} = {te};"));
            return (r, ft);
        }
        if let Some(r) = self.default_typed(&format!("(spec_present(cx, {e}) & {}u)", 1u64 << fi), &typed(&ft), &ft, pn) {
            return (r, ft);
        }
        let pv = self.path_val(pn);
        let rt = ft.join(&Ty::Heap(Hint::None));
        let r = self.fresh(rt.store());
        let fe = conv(&typed(&ft), &ft, &rt).unwrap_or_else(|| load.clone());
        self.emit(&format!("{r} = (spec_present(cx, {e}) & {}u) ? {fe} : {pv};", 1u64 << fi));
        (r, rt)
    }

    /// A field of type `ft` that may be absent, read as `ft` when the prototype's default (path
    /// `pn`) is the model's boolean or number: `present ? fe : default`, bailing if the default
    /// is not of that type after all. `None` for other fields.
    fn default_typed(&mut self, present: &str, fe: &str, ft: &Ty, pn: u32) -> Option<String> {
        let (check, unbox) = match (ft, self.paths[pn as usize].aval) {
            (Ty::Bool, AVal::Bool | AVal::Known(_)) => ("{d} != ETAG_TRUE && {d} != ETAG_FALSE", "(int)({d} & 1u)"),
            (Ty::Num, AVal::Num) => ("{d} >= FIRST_TAG_BITS", "u64_to_f64({d})"),
            _ => return None,
        };
        let d = self.path_val(pn);
        let r = self.fresh(ft.store());
        let (check, unbox) = (check.replace("{d}", &d), unbox.replace("{d}", &d));
        self.emit(&format!("if (!{present} && ({check})) SPEC_BAIL; {r} = {present} ? {fe} : {unbox};"));
        Some(r)
    }

    pub(super) fn put_by_id(&mut self, f: &mut Frame, st: &mut [Ty], obj: u8, val: u8, atom: u32, ic: u8) -> bool {
        let (oe, ot) = self.rd(f, st, obj);
        if !matches!(ot, Ty::Arena(..)) {
            self.flush_mark();
        }
        if let Ty::Heap(_) = ot {
            self.reuse[self.cur_clone as usize].writes = true;
            let ca = self.model.canon(atom);
            let Some(k) = self.hshadow.iter().position(|h| h.0 == ca).or_else(|| {
                (self.hshadow.len() < 16).then(|| {
                    self.hshadow.push((ca, atom));
                    self.unstable = true;
                    self.hshadow.len() - 1
                })
            }) else {
                self.bail();
                return false;
            };
            let (ve, vt) = self.rd(f, st, val);
            let Some(v) = self.heap_val(&ve, &vt) else { return false };
            let b = 1u32 << k;
            if self.snaps_on() {
                // A snapshot of the object would not see the write: re-execute, and stop
                // snapshotting objects this module's regions write.
                self.emit(&format!("if (__builtin_expect({}_snapped(cx, {oe}), 0)) {{ spec_snap_off = 1u; SPEC_BAIL; }}", self.prefix));
            }
            self.emit(&format!(
                "if (({oe} == (PTAG_OBJECT | (uint64_t)cx->vm->global_obj)) || ((cx->hset & {b}u) && cx->hobj[{k}] != {oe})) SPEC_BAIL; cx->hobj[{k}] = {oe}; cx->hval[{k}] = {v}; cx->hsite[{k}] = {}u; cx->hset |= {b}u;",
                (f.fn_id << 8) | u32::from(ic)
            ));
            // Paths through this property may go stale. Those below a class prototype (the
            // `Val` read fallbacks) re-execute if the write hits the prototype itself instead
            // of dropping every cached path.
            let parents: BTreeSet<u32> = self.paths.iter().filter(|p| self.model.canon(p.atom) == ca).filter_map(|p| p.parent).collect();
            let (protos, others): (Vec<u32>, Vec<u32>) = parents.into_iter().partition(|q| self.classes.iter().any(|c| c.proto_node == *q));
            for q in protos {
                self.emit(&format!("if (cx->pok[{q}] && cx->pv[{q}] == {oe}) SPEC_BAIL;"));
            }
            if !others.is_empty() {
                self.invalidate_paths(None, Some(ca));
            }
            return true;
        }
        if let Ty::Local(site, cls, _) = ot {
            if let Some(&fp) = self.param_sites.get(&site) {
                // Writing a by-value parameter: callers must share the object instead.
                if self.mut_params.insert(fp) {
                    self.unstable = true;
                }
                self.bail();
                return false;
            }
            let (ve, vt) = self.rd(f, st, val);
            if let Some(&(c, fi)) = self.frozen.get(&site) {
                // A copy is mutated: sharing would have shown the write elsewhere.
                self.unnest(c, fi);
                self.bail();
                return false;
            }
            let Some(fi) = self.add_field(cls, atom) else {
                self.bail();
                return false;
            };
            match self.nest_store(site, cls, fi, &ve, &vt) {
                Some(true) => {
                    let bit = 1u64 << fi;
                    self.emit(&format!("L{site}_pr |= {bit}u;"));
                    for t in st.iter_mut() {
                        if let Ty::Local(s2, _, p) = t
                            && *s2 == site
                        {
                            *p |= bit;
                        }
                    }
                    return true;
                }
                Some(false) => return false,
                None => {}
            }
            if matches!(vt, Ty::Local(..) | Ty::Args(_)) {
                self.escape_ty(&vt);
                self.bail();
                return false;
            }
            let Some(target) = self.local_target(site, fi, &vt) else { return false };
            let fv = var(site, &format!("f{fi}"), target.store()).replace('x', "L");
            self.decl(&fv, target.store());
            match conv(&ve, &vt, &target) {
                Some(c) if target.store() != Store::None => self.emit(&format!("{fv} = {c};")),
                Some(_) => {}
                None => {
                    self.bail();
                    return false;
                }
            }
            let bit = 1u64 << fi;
            self.emit(&format!("L{site}_pr |= {bit}u;"));
            for t in st.iter_mut() {
                if let Ty::Local(s2, _, p) = t
                    && *s2 == site
                {
                    *p |= bit;
                }
            }
            return true;
        }
        let Ty::Arena(cls, present, _) = ot else {
            f.effect_bails += 1;
            self.bail();
            return false;
        };
        let (ve, vt) = self.rd(f, st, val);
        let Some(fi) = self.add_field(cls, atom) else {
            self.bail();
            return false;
        };
        let Some(vv) = self.val(&ve, &vt) else {
            self.bail();
            return false;
        };
        self.note_field_ty(cls, fi, &vt);
        let bit = 1u64 << fi;
        // The add site is needed to materialize the object even when the bit is known present.
        if self.site(f.fn_id, ic, fi as u32, cls).is_none() {
            self.bail();
            return false;
        }
        if present & bit == 0 {
            match &mut self.pend_mark {
                Some((o, bits)) if *o == oe => *bits |= bit,
                _ => {
                    self.flush_mark();
                    self.pend_mark = Some((oe.clone(), bit));
                }
            }
        }
        if self.arena_frozen.contains(&cls) {
            // The object may have been copied into a local: a store must not diverge from it.
            self.emit(&format!("if (__builtin_expect(spec_frozen(cx, {oe}), 0)) SPEC_BAIL;"));
        }
        self.reuse[self.cur_clone as usize].writes = true;
        self.emit(&format!("spec_st(cx, {oe}, {fi}u, {vv});"));
        // Every register known to hold this object now knows the field exists.
        let g = match st[obj as usize] {
            Ty::Arena(_, _, g) if g != NO_GRP => g,
            _ => u16::from(obj),
        };
        for (q, t) in st.iter_mut().enumerate() {
            if let Ty::Arena(c, p, qg) = t
                && *c == cls
                && (q == g as usize || *qg == g)
            {
                *p |= bit;
            }
        }
        let _ = present;
        true
    }

    pub(super) fn construct(&mut self, f: &mut Frame, pc: usize, st: &[Ty], base: u8, args: &[(String, Ty)]) -> Option<(String, Ty)> {
        let (ce, ct) = self.rd(f, st, base);
        let Ty::Heap(Hint::Path(p)) = ct else {
            self.bail();
            return None;
        };
        let Expect::Fn(fn_id) = self.paths[p as usize].expect else {
            self.bail();
            return None;
        };
        self.note_eager(p);
        let proto_atom = self.model.sid("prototype")?;
        let pn = self.path(Some(p), proto_atom);
        let pv = self.path_val(pn);
        let cls = self.class_for(pn);
        if self.snaps.ctor.insert(cls) {
            self.unstable = true;
        }
        let site = self.site_id(f.key, pc, u16::MAX);
        if !self.escaped.contains(&site) {
            let prv = format!("L{site}_pr");
            self.vars.insert((prv.clone(), "uint32_t"));
            self.emit(&format!("{prv} = 0u;"));
            // A new instance: earlier copies of this site's previous object do not freeze it.
            self.frozen.remove(&site);
            if self.imported.contains(&cls) {
                self.vars.insert((format!("L{site}_og"), "uint64_t"));
                self.emit(&format!("L{site}_og = 0;"));
            }
            self.last_inline = u32::MAX;
            let (_, rt) = self.inline_call(f, pc, fn_id, (String::new(), Ty::Local(site, cls, 0)), args)?;
            let present = self.next.this_present.get(&self.last_inline).copied().unwrap_or(0);
            if rt != Ty::Undef {
                self.bail();
                return None;
            }
            return Some((String::new(), Ty::Local(site, cls, present)));
        }
        let o = self.fresh(Store::V);
        let p = &self.prefix;
        // Fields the constructor stores before reading any field are present from birth: their
        // stores need no presence update.
        // @ref LLP 0033#4-the-region-compiler — presence at allocation
        let born = self.born_present.get(&site).copied().unwrap_or(0);
        self.reuse[self.cur_clone as usize].opaque = true;
        self.emit(&format!(
            "{o} = spec_new(cx, {cls}u, {p}_SPEC_NF{cls}, (uint32_t){pv}, (uint32_t){ce}); if (__builtin_expect(!{o}, 0)) SPEC_BAIL;"
        ));
        if born != 0 {
            self.emit(&format!("{{ uint32_t b = {born}u; memcpy(spec_p(cx, {o}), &b, 4); }}"));
        }
        let this = (o.clone(), Ty::Arena(cls, born, NO_GRP));
        self.last_inline = u32::MAX;
        let reads = self.field_reads;
        let (_, rt) = self.inline_call(f, pc, fn_id, this, args)?;
        let present = self.next.this_present.get(&self.last_inline).copied().unwrap_or(0);
        let want = if self.field_reads == reads { present } else { 0 };
        if want != born {
            if want == 0 {
                self.born_present.remove(&site);
            } else {
                self.born_present.insert(site, want);
            }
            self.unstable = true;
        }
        match rt {
            Ty::Undef => {}
            _ => {
                self.bail();
                return None;
            }
        }
        Some((o, Ty::Arena(cls, present, NO_GRP)))
    }
}
