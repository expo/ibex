//! Local objects held by value in fields of other local objects.
//!
//! Storing a local object into a local object's field copies its fields into variables of the
//! field's nested site instead of giving it an arena address; reading the field copies them out
//! again. A heap object of the same class is imported field by field. Copies are only
//! equivalent to sharing while nobody mutates a shared object, so every site holding a copy
//! (or copied from) is frozen: a field write to a frozen site, or its escape, makes that field
//! fall back to ordinary storage from the next pass on.
//!
//! @ref LLP 0033#4-the-region-compiler — nested value fields

use super::*;

/// Nesting depth limit (a class nested in itself would never end).
const MAX_NEST: u32 = 3;

impl<'m> Gen<'m> {
    /// The site holding the object nested in field `fi` of local site `site`.
    pub(crate) fn nested_site(&mut self, site: u32, fi: usize) -> u32 {
        self.site_id(0xC000_0000 | site, fi, 0xD000)
    }

    /// The nested site and class field `fi` of `site` holds, if it nests.
    pub(crate) fn nest_class(&mut self, site: u32, cls: u32, fi: usize) -> Option<(u32, u32)> {
        if self.nest_no.contains(&(cls, fi)) {
            return None;
        }
        if let Ty::Local(ns, vc, _) = self.local_fty(site, fi) {
            return Some((ns, vc));
        }
        let vc = *self.nest_vc.get(&(cls, fi))?;
        Some((self.nested_site(site, fi), vc))
    }

    /// Field `(cls, fi)` stops nesting from the next pass on (`cls == u32::MAX`: return join
    /// `fi` stops importing, see `snap.rs`).
    pub(crate) fn unnest(&mut self, cls: u32, fi: usize) {
        let new = if cls == u32::MAX { self.snaps.ret_noimport.insert(fi as u32) } else { self.nest_no.insert((cls, fi)) };
        if new {
            self.unstable = true;
        }
    }

    /// Leaf variables of local object `site` in a fixed order: (name suffix, C variable, type);
    /// `None` types are copied as raw words (presence bits, origin pointer).
    pub(crate) fn leaves(&mut self, site: u32, cls: u32, commit: bool) -> Vec<(String, String, Option<Ty>)> {
        let mut out = Vec::new();
        self.leaves_into(site, cls, String::new(), 0, commit, &mut out);
        out
    }

    fn leaves_into(&mut self, site: u32, cls: u32, pre: String, depth: u32, commit: bool, out: &mut Vec<(String, String, Option<Ty>)>) {
        self.vars.insert((format!("L{site}_pr"), "uint32_t"));
        out.push((format!("{pre}pr"), format!("L{site}_pr"), None));
        if self.imported.contains(&cls) {
            self.vars.insert((format!("L{site}_og"), "uint64_t"));
            out.push((format!("{pre}og"), format!("L{site}_og"), None));
        }
        for fi in 0..self.classes[cls as usize].fields.len() {
            let ft = if commit { self.local_fty_commit(site, fi) } else { self.local_fty(site, fi) };
            match ft {
                Ty::Local(ns, vc, _) if depth < MAX_NEST => self.leaves_into(ns, vc, format!("{pre}n{fi}_"), depth + 1, commit, out),
                _ if ft.store() != Store::None => {
                    let v = var(site, &format!("f{fi}"), ft.store()).replace('x', "L");
                    self.decl(&v, ft.store());
                    out.push((format!("{pre}f{fi}"), v, Some(ft)));
                }
                _ => {}
            }
        }
    }

    /// Copy local object `src` into site `dst` (same class), nested objects included; `false`
    /// after bailing. A frozen source freezes the copy.
    pub(crate) fn copy_obj(&mut self, src: u32, dst: u32, cls: u32, depth: u32) -> bool {
        if let Some(&o) = self.frozen.get(&src) {
            self.frozen.insert(dst, o);
        }
        if self.may_og.contains(&src) && self.may_og.insert(dst) {
            self.unstable = true;
        }
        self.vars.insert((format!("L{src}_pr"), "uint32_t"));
        self.vars.insert((format!("L{dst}_pr"), "uint32_t"));
        self.emit(&format!("L{dst}_pr = L{src}_pr;"));
        if self.imported.contains(&cls) {
            self.vars.insert((format!("L{src}_og"), "uint64_t"));
            self.vars.insert((format!("L{dst}_og"), "uint64_t"));
            self.emit(&format!("L{dst}_og = L{src}_og;"));
        }
        for fi in 0..self.classes[cls as usize].fields.len() {
            let ts = self.local_fty(src, fi);
            if let Ty::Local(nsrc, vc, p) = ts {
                if depth >= MAX_NEST {
                    self.bail();
                    return false;
                }
                let nd = self.nested_site(dst, fi);
                match self.local_target(dst, fi, &Ty::Local(nd, vc, p)) {
                    Some(Ty::Local(n2, ..)) if n2 == nd => {}
                    Some(_) => {
                        self.unnest(cls, fi);
                        self.bail();
                        return false;
                    }
                    None => return false,
                }
                if !self.copy_obj(nsrc, nd, vc, depth + 1) {
                    return false;
                }
                continue;
            }
            if ts == Ty::Bot || ts.store() == Store::None {
                continue;
            }
            if matches!(ts, Ty::Heap(_) | Ty::Arena(..) | Ty::Val)
                && let Some((nd, vc)) = self.nest_class(dst, cls, fi)
                && !matches!(ts, Ty::Arena(c, ..) if c != vc)
            {
                // A heap or arena value meets a field that holds objects by value: import it.
                let sv = var(src, &format!("f{fi}"), ts.store()).replace('x', "L");
                self.decl(&sv, ts.store());
                if !self.import(dst, cls, fi, nd, vc, &sv, &ts) {
                    return false;
                }
                continue;
            }
            let Some(tt) = self.local_target(dst, fi, &ts) else { return false };
            let sv = var(src, &format!("f{fi}"), ts.store()).replace('x', "L");
            let dv = var(dst, &format!("f{fi}"), tt.store()).replace('x', "L");
            self.decl(&sv, ts.store());
            self.decl(&dv, tt.store());
            match conv(&sv, &ts, &tt) {
                Some(c) => self.emit(&format!("{dv} = {c};")),
                None => {
                    self.bail();
                    return false;
                }
            }
        }
        true
    }

    /// Commit the field types of by-value parameter site `ps` for an argument `src`; `false`
    /// after bailing.
    pub(crate) fn commit_param(&mut self, src: u32, ps: u32, cls: u32, depth: u32) -> bool {
        for fi in 0..self.classes[cls as usize].fields.len() {
            match self.local_fty(src, fi) {
                Ty::Local(nsrc, vc, p) => {
                    let nd = self.nested_site(ps, fi);
                    if depth >= MAX_NEST || !self.nest_target(ps, cls, fi, nd, vc, p) || !self.commit_param(nsrc, nd, vc, depth + 1) {
                        return false;
                    }
                }
                ts if ts == Ty::Bot || ts.store() == Store::None => {
                    self.local_fty_commit(ps, fi);
                }
                ts => {
                    if self.local_target(ps, fi, &ts).is_none() {
                        return false;
                    }
                }
            }
        }
        true
    }

    /// `site.field[fi] = value` for a nestable field; `None` if the store is not a nested one.
    pub(super) fn nest_store(&mut self, site: u32, cls: u32, fi: usize, ve: &str, vt: &Ty) -> Option<bool> {
        if self.nest_no.contains(&(cls, fi)) {
            return None;
        }
        match *vt {
            Ty::Local(a, vc, ap) if vc != cls => {
                if self.nest_vc.insert((cls, fi), vc) != Some(vc) {
                    self.unstable = true;
                }
                let ns = self.nested_site(site, fi);
                if !self.nest_target(site, cls, fi, ns, vc, ap) || !self.copy_obj(a, ns, vc, 0) {
                    return Some(false);
                }
                self.frozen.insert(a, (cls, fi));
                self.frozen.insert(ns, (cls, fi));
                Some(true)
            }
            Ty::Heap(_) | Ty::Arena(..) | Ty::Val => {
                let (ns, vc) = self.nest_class(site, cls, fi)?;
                if matches!(vt, Ty::Arena(c, ..) if *c != vc) {
                    return None;
                }
                Some(self.import(site, cls, fi, ns, vc, ve, vt))
            }
            Ty::Undef | Ty::Null | Ty::Bot if self.nest_class(site, cls, fi).is_some() => {
                // shortcut: storing undefined/null into a nested field re-executes generically
                // (types seen before a callee settles); unnest if a program really does it.
                self.bail();
                Some(false)
            }
            _ => None,
        }
    }

    fn nest_target(&mut self, site: u32, cls: u32, fi: usize, ns: u32, vc: u32, p: u64) -> bool {
        match self.local_target(site, fi, &Ty::Local(ns, vc, p)) {
            Some(Ty::Local(n2, ..)) if n2 == ns => true,
            Some(_) => {
                self.unnest(cls, fi);
                self.bail();
                false
            }
            None => false,
        }
    }

    /// Copy heap object `ve` of class `vc` into nested site `ns`: same prototype required, every
    /// class field read once, the object kept as the origin for other properties.
    #[allow(clippy::too_many_arguments)]
    fn import(&mut self, site: u32, cls: u32, fi: usize, ns: u32, vc: u32, ve: &str, t: &Ty) -> bool {
        let bits = match t {
            Ty::Heap(_) => self.import_heap(ns, vc, ve),
            _ => self.import_arena(ns, vc, ve, matches!(t, Ty::Val)),
        };
        let Some(bits) = bits else { return false };
        self.frozen.insert(ns, (cls, fi));
        self.nest_target(site, cls, fi, ns, vc, bits)
    }

    /// Copy arena object `ve` (of class `vc`, checked) into local site `ns` and freeze it: later
    /// stores into it re-execute. A `Val` that is not an arena object is imported from the heap.
    pub(crate) fn import_arena(&mut self, ns: u32, vc: u32, ve: &str, maybe_heap: bool) -> Option<u64> {
        if self.arena_frozen.insert(vc) {
            self.unstable = true;
        }
        let mut code = format!("if (__builtin_expect(spec_cls(cx, {ve}) != {vc}u, 0)) SPEC_BAIL; spec_freeze(cx, {ve}); L{ns}_pr = spec_present(cx, {ve});");
        self.vars.insert((format!("L{ns}_pr"), "uint32_t"));
        if self.imported.contains(&vc) {
            self.vars.insert((format!("L{ns}_og"), "uint64_t"));
            let _ = write!(code, " L{ns}_og = 0;");
        }
        for j in 0..self.classes[vc as usize].fields.len() {
            let ft = match self.field_ty(vc, j) {
                Ty::Bot => continue,
                Ty::Arena(c, ..) => Ty::Arena(c, 0, NO_GRP),
                x => x,
            };
            let tt = self.local_target(ns, j, &ft)?;
            if tt.store() == Store::None {
                continue;
            }
            let dv = var(ns, &format!("f{j}"), tt.store()).replace('x', "L");
            self.decl(&dv, tt.store());
            let raw = format!("spec_ld(cx, {ve}, {j}u)");
            // The word holds the field's storage: unbox it before converting.
            let load = match ft {
                Ty::Num => format!("u64_to_f64({raw})"),
                Ty::Bool => format!("(int)({raw} & 1u)"),
                _ => raw.clone(),
            };
            let Some(c) = conv(&load, &ft, &tt).or_else(|| conv(&raw, &Ty::Val, &tt)) else {
                self.bail();
                return None;
            };
            let _ = write!(code, " {dv} = {c};");
        }
        if !maybe_heap {
            self.emit(&format!("{{ {code} }}"));
            return Some(0);
        }
        self.emit(&format!("if (SPEC_IS_ARENA({ve})) {{ {code} }} else {{"));
        let r = self.import_heap(ns, vc, ve);
        self.emit("}");
        r.map(|_| 0)
    }

    /// Copy heap object `ve` into local site `ns` of class `vc`; the presence bits, or `None`
    /// after bailing.
    pub(crate) fn import_heap(&mut self, ns: u32, vc: u32, ve: &str) -> Option<u64> {
        if self.imported.insert(vc) {
            self.unstable = true;
        }
        let proto = self.classes[vc as usize].proto_node;
        let pv = self.path_val(proto);
        self.emit(&format!("if (__builtin_expect(!spec_is_inst(cx, {ve}, {pv}), 0)) SPEC_BAIL;"));
        self.vars.insert((format!("L{ns}_og"), "uint64_t"));
        self.vars.insert((format!("L{ns}_pr"), "uint32_t"));
        self.emit(&format!("L{ns}_og = {ve};"));
        if self.may_og.insert(ns) {
            self.unstable = true;
        }
        let mut bits = 0u64;
        for j in 0..self.classes[vc as usize].fields.len() {
            let atom = self.classes[vc as usize].fields[j];
            let (k, m) = (self.import_pic(), self.memo());
            let t = self.fresh(Store::V);
            self.emit(&format!("if (__builtin_expect(!spec_get_memo(cx, {ve}, {atom}u, &cx->pics[2u * SPEC_NP + {k}u], {m}u, &{t}), 0)) SPEC_BAIL;"));
            let tt = self.local_target(ns, j, &Ty::Heap(Hint::None))?;
            let dv = var(ns, &format!("f{j}"), tt.store()).replace('x', "L");
            self.decl(&dv, tt.store());
            let Some(c) = conv(&t, &Ty::Heap(Hint::None), &tt) else {
                self.bail();
                return None;
            };
            self.emit(&format!("{dv} = {c};"));
            bits |= 1 << j;
        }
        self.emit(&format!("L{ns}_pr = {bits}u;"));
        Some(bits)
    }

    /// A Pic4 slot of its own for an import read.
    fn import_pic(&mut self) -> u32 {
        self.imports += 1;
        self.imports - 1
    }

    /// Read nested field `fi` of `site`: a frozen copy at this instruction's read site.
    pub(super) fn nest_read(&mut self, site: u32, cls: u32, fi: usize, present: u64, (ns, vc, p): (u32, u32, u64)) -> (String, Ty) {
        if present & (1 << fi) == 0 {
            // Absent would mean the prototype's value: re-execute generically then.
            self.vars.insert((format!("L{site}_pr"), "uint32_t"));
            self.emit(&format!("if (__builtin_expect(!(L{site}_pr & {}u), 0)) SPEC_BAIL;", 1u64 << fi));
        }
        let (k, pc) = self.cur_pc;
        let rs = self.site_id(k, pc, 0xD100);
        if !self.copy_obj(ns, rs, vc, 0) {
            return (String::new(), Ty::Val);
        }
        self.frozen.insert(rs, (cls, fi));
        (String::new(), Ty::Local(rs, vc, p))
    }

    /// A property outside class `cls`'s fields of a value that may be an imported heap object.
    pub(super) fn origin_get(&mut self, site: u32, atom: u32, proto_val: &str) -> (String, Ty) {
        let (k, m) = (self.import_pic(), self.memo());
        let r = self.fresh(Store::V);
        self.vars.insert((format!("L{site}_og"), "uint64_t"));
        self.emit(&format!(
            "if (L{site}_og) {{ if (__builtin_expect(!spec_get_memo(cx, L{site}_og, {atom}u, &cx->pics[2u * SPEC_NP + {k}u], {m}u, &{r}), 0)) SPEC_BAIL; }} else {r} = {proto_val};"
        ));
        (r, Ty::Heap(Hint::Key(atom)))
    }

    /// Whether local object `site` (nested objects included) may point into the arena.
    pub(crate) fn local_reaches(&self, site: u32, cls: u32, depth: u32) -> bool {
        (0..self.classes[cls as usize].fields.len()).any(|fi| match self.local_fty(site, fi) {
            Ty::Local(ns, vc, _) => depth >= MAX_NEST || self.local_reaches(ns, vc, depth + 1),
            t => t.may_be_arena(),
        })
    }
}
