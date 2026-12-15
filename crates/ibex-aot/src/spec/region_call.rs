//! Call lowering for speculative regions: known targets are inlined, path-resolved builtins
//! become C, `fn.apply(this, arguments)` forwards the inline frame's arguments, and calls on
//! unknown receivers switch over the closures the module stores under that property name.
//!
//! @ref LLP 0033#4-the-region-compiler — call lowering

use super::region::{Expect, Frame, Gen};
use super::ty::{Hint, NO_GRP, Store, Ty, conv};
use crate::analyze::DecodedOp;

const MAX_CANDIDATES: usize = 4;

/// A call operand: C expression, type, and the caller register it came from.
pub(crate) type Opnd = (String, Ty, Option<u8>);

impl Gen<'_> {
    /// Lower a call instruction. `None` if `op` is not a call; otherwise whether control
    /// falls through.
    pub(crate) fn lower_call(&mut self, f: &mut Frame, pc: usize, st: &mut [Ty], op: DecodedOp) -> Option<bool> {
        let rd = |g: &mut Self, st: &[Ty], r: u8| -> Opnd {
            let (e, t) = g.rd(f, st, r);
            (e, t, Some(r))
        };
        let undef: Opnd = (String::new(), Ty::Undef, None);
        let mut snap_mk = None;
        let (dst, callee, this, args): (u8, Opnd, Opnd, Vec<Opnd>) = match op {
            DecodedOp::CallProp0 { dst, obj, atom, ic }
            | DecodedOp::CallProp1 { dst, obj, atom, ic, .. }
            | DecodedOp::CallProp2 { dst, obj, atom, ic, .. } => {
                let mut plain = Vec::new();
                if let DecodedOp::CallProp1 { a0, .. } | DecodedOp::CallProp2 { a0, .. } = op {
                    plain.push(self.rd(f, st, a0));
                }
                if let DecodedOp::CallProp2 { a1, .. } = op {
                    plain.push(self.rd(f, st, a1));
                }
                let (oe, ot) = self.rd(f, st, obj);
                snap_mk = self.snap_call(f, pc, (&oe, &ot), u32::from(atom), &plain);
                let (ce, ct) = match self.method_fid(f, st, obj, u32::from(atom), ic) {
                    Some(r) => r,
                    None => {
                        let Some(r) = self.get_by_id(f, st, obj, u32::from(atom), ic) else { return Some(false) };
                        r
                    }
                };
                let regs = [a_reg(op, 0), a_reg(op, 1)];
                let args = plain.into_iter().zip(regs).map(|((e, t), r)| (e, t, r)).collect();
                self.callee_atom = Some(u32::from(atom));
                (dst, (ce, ct, None), (oe, ot, Some(obj)), args)
            }
            DecodedOp::CallThis0 { dst, callee, this_r } => (dst, rd(self, st, callee), rd(self, st, this_r), vec![]),
            DecodedOp::CallThis1 { dst, callee, this_r, a0 } => {
                (dst, rd(self, st, callee), rd(self, st, this_r), vec![rd(self, st, a0)])
            }
            DecodedOp::CallThis2 { dst, callee, this_r, a0, a1 } => {
                (dst, rd(self, st, callee), rd(self, st, this_r), vec![rd(self, st, a0), rd(self, st, a1)])
            }
            DecodedOp::Call { dst, base, argc } => {
                let args = (0..argc).map(|k| rd(self, st, base + 2 + k)).collect();
                (dst, rd(self, st, base), rd(self, st, base + 1), args)
            }
            DecodedOp::Call0 { dst, callee } => (dst, rd(self, st, callee), undef, vec![]),
            DecodedOp::Call1 { dst, callee, a0 } => (dst, rd(self, st, callee), undef, vec![rd(self, st, a0)]),
            DecodedOp::Call2 { dst, callee, a0, a1 } => {
                (dst, rd(self, st, callee), undef, vec![rd(self, st, a0), rd(self, st, a1)])
            }
            DecodedOp::Call3 { dst, callee, a0, a1, a2 } => {
                (dst, rd(self, st, callee), undef, vec![rd(self, st, a0), rd(self, st, a1), rd(self, st, a2)])
            }
            _ => return None,
        };
        let atom = self.callee_atom.take();
        let r = self.call_value(f, pc, st, callee, this, &args, atom);
        let r = match snap_mk {
            Some(mk) => {
                if let Some((e, t)) = r {
                    self.merge_into(mk, &e, &t);
                }
                self.emit(&format!("M{mk}:;"));
                self.merged(mk)
            }
            None => r,
        };
        match r {
            Some((e, t)) => {
                self.set_reg(f, st, dst, &e, t);
                Some(true)
            }
            None => Some(false),
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn call_value(
        &mut self,
        f: &mut Frame,
        pc: usize,
        st: &mut [Ty],
        callee: Opnd,
        this: Opnd,
        args: &[Opnd],
        atom: Option<u32>,
    ) -> Option<(String, Ty)> {
        let (ce, ct, _) = callee;
        match ct {
            Ty::Heap(Hint::Path(n)) => match self.paths[n as usize].expect {
                Expect::Fn(fid) => {
                    self.note_eager(n);
                    self.known_call(f, pc, st, fid, this, args)
                }
                Expect::Native(bid) => {
                    self.note_eager(n);
                    self.native_call(f, pc, st, bid, this, args)
                }
                Expect::Any => {
                    let a = Some(self.paths[n as usize].atom);
                    self.poly_call(f, pc, st, &ce, this, args, a)
                }
            },
            Ty::Heap(Hint::Key(a)) => self.poly_call(f, pc, st, &ce, this, args, Some(a)),
            Ty::Heap(Hint::Inv(n)) => {
                let a = atom.or_else(|| self.inv_atom(n));
                self.poly_call(f, pc, st, &ce, this, args, a)
            }
            Ty::Heap(Hint::None) | Ty::Val => self.poly_call(f, pc, st, &ce, this, args, atom),
            _ => {
                self.bail();
                None
            }
        }
    }

    fn known_call(&mut self, f: &mut Frame, pc: usize, st: &mut [Ty], fid: u32, this: Opnd, args: &[Opnd]) -> Option<(String, Ty)> {
        let a: Vec<(String, Ty)> = args.iter().map(|(e, t, _)| (e.clone(), t.clone())).collect();
        self.reset_last_inline();
        let r = self.inline_call(f, pc, fid, (this.0.clone(), this.1.clone()), &a);
        // The callee may have added fields to `this`: share what it proved at every return.
        if let Some(bits) = self.last_this_present() {
            match (this.2, &this.1) {
                (Some(r_this), Ty::Arena(cls, _, _)) => learn(st, r_this, *cls, bits),
                (_, Ty::Local(site, _, _)) => {
                    for t in st.iter_mut() {
                        if let Ty::Local(s2, _, p) = t
                            && s2 == site
                        {
                            *p |= bits;
                        }
                    }
                }
                _ => {}
            }
        }
        r
    }

    #[allow(clippy::too_many_arguments)]
    fn native_call(&mut self, f: &mut Frame, pc: usize, st: &mut [Ty], bid: u32, this: Opnd, args: &[Opnd]) -> Option<(String, Ty)> {
        if bid == 132 {
            // Function.prototype.apply: `this` is the target, args[0] the receiver, args[1] the list.
            let recv = args.first().cloned().unwrap_or((String::new(), Ty::Undef, None));
            let list: Vec<Opnd> = match args.get(1).map(|a| &a.1) {
                None | Some(Ty::Undef | Ty::Null) => vec![],
                Some(Ty::Args(k)) => match self.frame_args(*k) {
                    Some(v) => v.into_iter().map(|(e, t)| (e, t, None)).collect(),
                    None => {
                        self.bail();
                        return None;
                    }
                },
                _ => {
                    self.bail();
                    return None;
                }
            };
            return self.call_value(f, pc, st, this, recv, &list, None);
        }
        let mut xs = Vec::new();
        for (e, t, _) in args {
            xs.push(self.num(e, t));
        }
        let e = match (bid, xs.as_slice()) {
            (90, [x]) => format!("fabs({x})"),
            (91, [x]) => format!("floor({x})"),
            (92, [x]) => format!("ceil({x})"),
            (94, [x]) => format!("trunc({x})"),
            (97, [x]) => format!("sqrt({x})"),
            (99, [x]) => format!("sin({x})"),
            (100, [x]) => format!("cos({x})"),
            (101, [x]) => format!("log({x})"),
            (102, [x]) => format!("exp({x})"),
            (95, [a, b]) => format!("spec_min({a}, {b})"),
            (96, [a, b]) => format!("spec_max({a}, {b})"),
            (98, [a, b]) => format!("spec_pow({a}, {b})"),
            _ => {
                self.bail();
                return None;
            }
        };
        let r = self.fresh(Store::D);
        self.emit(&format!("{r} = {e};"));
        Some((r, Ty::Num))
    }

    /// Switch over the module closures stored under `atom` and inline each.
    #[allow(clippy::too_many_arguments)]
    fn poly_call(
        &mut self,
        f: &mut Frame,
        pc: usize,
        _st: &mut [Ty],
        callee: &str,
        this: Opnd,
        args: &[Opnd],
        atom: Option<u32>,
    ) -> Option<(String, Ty)> {
        // Take it before any return: a later call must not see this call's callee.
        let pre_fid = self.pre_fid.take();
        let cands: Vec<u32> = atom
            .and_then(|a| self.model.key_fns.get(&self.model.canon(a)))
            .map(|s| s.iter().copied().collect())
            .unwrap_or_default();
        if cands.is_empty() || cands.len() > MAX_CANDIDATES {
            self.bail();
            return None;
        }
        let fid = match pre_fid {
            Some(fid) => fid,
            None => {
                let fid = self.fresh(Store::V);
                self.emit(&format!("{fid} = spec_fid(cx, {callee});"));
                fid
            }
        };
        if let [c] = cands[..] {
            // One candidate: guard it and continue with its result directly.
            self.emit(&format!("if (__builtin_expect({fid} != {c}u, 0)) SPEC_BAIL;"));
            let a: Vec<(String, Ty)> = args.iter().map(|(e, t, _)| (e.clone(), t.clone())).collect();
            return self.inline_call(f, pc, c, (this.0.clone(), this.1.clone()), &a);
        }
        let mk = self.merge_key(f, pc);
        for &c in &cands {
            self.emit(&format!("if ({fid} == {c}u) {{"));
            let a: Vec<(String, Ty)> = args.iter().map(|(e, t, _)| (e.clone(), t.clone())).collect();
            let this_t = (this.0.clone(), this.1.clone());
            if let Some((e, t)) = self.inline_call(f, pc, c, this_t, &a) {
                self.merge_into(mk, &e, &t);
            }
            self.emit("}");
        }
        self.bail();
        self.emit(&format!("M{mk}:;"));
        self.merged(mk)
    }
}

/// Register of argument `k` of a `CallProp` instruction.
fn a_reg(op: DecodedOp, k: usize) -> Option<u8> {
    match (op, k) {
        (DecodedOp::CallProp1 { a0, .. } | DecodedOp::CallProp2 { a0, .. }, 0) => Some(a0),
        (DecodedOp::CallProp2 { a1, .. }, 1) => Some(a1),
        _ => None,
    }
}

/// Mark field bits `bits` present on register `r` and every register known to alias it.
pub(crate) fn learn(st: &mut [Ty], r: u8, cls: u32, bits: u64) {
    let g = match st.get(r as usize) {
        Some(Ty::Arena(_, _, g)) if *g != NO_GRP => *g,
        _ => u16::from(r),
    };
    for (q, t) in st.iter_mut().enumerate() {
        if let Ty::Arena(c, p, qg) = t
            && *c == cls
            && (q == g as usize || *qg == g)
        {
            *p |= bits;
        }
    }
}

/// Unused-import guard for `conv` in builds without call merges.
#[allow(dead_code)]
fn _c(e: &str) -> Option<String> {
    conv(e, &Ty::Num, &Ty::Val)
}
