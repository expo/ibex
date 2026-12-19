//! Calls lowered as typed clones: one C function per (callee, parameter types), local objects
//! passed and returned by value.
//!
//! @ref LLP 0033#4-the-region-compiler — typed clones

use super::*;

impl<'m> Gen<'m> {
    pub(super) fn clone_call(&mut self, f: &Frame, pc: usize, fn_id: u32, this: (String, Ty), args: &[(String, Ty)]) -> Option<(String, Ty)> {
        let nparams = self.fa(fn_id)?.meta.num_params as usize;
        let all: Vec<(String, Ty)> = std::iter::once(this)
            .chain((0..nparams).map(|i| args.get(i).cloned().unwrap_or((String::new(), Ty::Undef))))
            .collect();
        let mut tys = Vec::new();
        for (i, (_, t)) in all.iter().enumerate() {
            let k = match t {
                Ty::Local(site, cls, _) if !self.mut_params.contains(&(fn_id, i)) && !self.param_sites.contains_key(site) => {
                    Some(TyKey::Obj(*cls))
                }
                Ty::Local(..) => {
                    self.escape_ty(t);
                    None
                }
                t => TyKey::of(t),
            };
            tys.push(k);
        }
        for a in args.iter().skip(nparams) {
            self.escape_ty(&a.1);
        }
        let Some(tys) = tys.into_iter().collect::<Option<Vec<_>>>() else {
            self.bail();
            return None;
        };
        let sig = CloneSig { fn_id, tys };
        let cid = match self.clone_idx.get(&sig) {
            Some(&c) => c,
            None => {
                let c = self.clones.len() as u32;
                self.clones.push(sig.clone());
                self.clone_idx.insert(sig.clone(), c);
                self.unstable = true;
                c
            }
        };
        self.clone_calls.insert((self.cur_clone, cid));
        self.reuse[self.cur_clone as usize].calls.insert(cid);
        self.field_reads += 1;
        let ckey = self.frame_key(u32::MAX, cid as usize, fn_id);
        let mut call = format!("{}_sc{cid}(cx", self.prefix);
        for (i, k) in sig.tys.iter().enumerate() {
            let (e, at) = all[i].clone();
            if let (TyKey::Obj(cls), Ty::Local(src, ..)) = (k, &at) {
                // Copy the object's fields into the callee's parameter site types.
                let ps = self.site_id(ckey, 0, 0xF000 + i as u16);
                let mut src = *src;
                if (0..self.classes[*cls as usize].fields.len())
                    .any(|fi| matches!(self.local_fty(src, fi), Ty::Heap(_)) && self.nest_class(ps, *cls, fi).is_some())
                {
                    // Heap values meet by-value fields of the parameter: pass an importing copy.
                    let tmp = self.site_id(f.key, pc, 0xD200 + i as u16);
                    for fi in 0..self.classes[*cls as usize].fields.len() {
                        if let Some((_, vc)) = self.nest_class(ps, *cls, fi)
                            && self.nest_vc.insert((*cls, fi), vc) != Some(vc)
                        {
                            self.unstable = true;
                        }
                    }
                    if !self.copy_obj(src, tmp, *cls, 0) {
                        return None;
                    }
                    src = tmp;
                }
                let src = &src;
                if !self.commit_param(*src, ps, *cls, 0) {
                    return None;
                }
                let have: Vec<(String, String, Option<Ty>)> = self.leaves(*src, *cls, false);
                for (suf, _, tt) in self.leaves(ps, *cls, true) {
                    let arg = match (have.iter().find(|h| h.0 == suf), &tt) {
                        (Some((_, sv, None)), _) => sv.clone(),
                        (Some((_, sv, Some(ts))), Some(tt)) => conv(sv, ts, tt)?,
                        _ => "0".to_string(),
                    };
                    let _ = write!(call, ", {arg}");
                }
                continue;
            }
            let t = k.ty();
            if t.store() == Store::None {
                continue;
            }
            let _ = write!(call, ", {}", conv(&e, &at, &t)?);
        }
        // Parameter field types are committed above even before the clone can return: its
        // first return may depend on them.
        let ret = self.prev.clone_rets.get(&cid).cloned().unwrap_or(Ty::Bot);
        if ret == Ty::Bot {
            self.bail();
            return None;
        }
        let pre = "cx->fuel += fl; fl = 0; if (__builtin_expect(++cx->depth > 200u, 0)) SPEC_BAIL;";
        if let Ty::Local(rsite, cls, _) = ret {
            if (0..self.classes[cls as usize].fields.len()).any(|fi| matches!(self.local_fty(rsite, fi), Ty::Local(..))) {
                self.bail();
                return None;
            }
            // By-value result: a fresh local object of this call site.
            let rs = self.site_id(f.key, pc, 0xEFFF);
            if self.escaped.contains(&rs) {
                self.escape(rsite);
                self.bail();
                return None;
            }
            let rp = format!("L{rs}_pr");
            self.vars.insert((rp.clone(), "uint32_t"));
            let _ = write!(call, ", &{rp}");
            let mut post = String::new();
            if self.imported.contains(&cls) {
                self.vars.insert((format!("L{rs}_og"), "uint64_t"));
                let _ = write!(post, " L{rs}_og = 0;");
            }
            for fi in 0..self.classes[cls as usize].fields.len() {
                let ft = self.local_fty_commit(rsite, fi);
                if ft.store() == Store::None {
                    continue;
                }
                let tmp = self.fresh(ft.store());
                let _ = write!(call, ", &{tmp}");
                let tt = self.local_target(rs, fi, &ft)?;
                let dv = var(rs, &format!("f{fi}"), tt.store()).replace('x', "L");
                self.decl(&dv, tt.store());
                let _ = write!(post, " {dv} = {};", conv(&tmp, &ft, &tt)?);
            }
            self.emit(&format!("{pre} if (!{call})) SPEC_BAIL; cx->depth--;{post}"));
            return Some((String::new(), Ty::Local(rs, cls, 0)));
        }
        let rs = if ret.store() == Store::None { Store::V } else { ret.store() };
        let r = self.fresh(rs);
        self.emit(&format!("{pre} if (!{call}, &{r})) SPEC_BAIL; cx->depth--;"));
        let t = if ret.store() == Store::None { Ty::Val } else { ret };
        Some((r, t))
    }

}
