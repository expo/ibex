//! Scene snapshots: heap objects of classes the closed-world model saw constructed are copied,
//! once per region invocation, into frozen arena objects with unboxed fields.
//!
//! A heap read whose result may be such an object (a property the model stores instances
//! under, or a heap array element) converts its result through a per-invocation table: the
//! first conversion of an object checks its prototype against every snapshot class, reads all
//! its own properties by name (their number must match the object's own property count),
//! checks each against the field type the region reads it as, and snapshots nested objects
//! the same way. Later reads are arena loads. Anything unexpected leaves the heap value as is.
//! A snapshot keeps the heap object as its origin: equality, deferred writes and
//! materialization see the heap object, and a deferred write to a snapshotted object bails
//! and turns snapshots off for the module.
//!
//! @ref LLP 0033#5-scene-snapshots — per-invocation copies of heap objects

use super::*;

/// Nesting depth of snapshots built from one conversion.
const MAX_SNAP_DEPTH: u32 = 4;
/// Classes tried by class-switch dispatch of a method call.
const MAX_SWITCH: usize = 4;

#[derive(Default)]
pub(crate) struct Snaps {
    /// Snapshot classes with the fields every model instance owns.
    pub cls: BTreeMap<u32, u64>,
    /// Field types of model instances, by (class, field).
    pub ty: HashMap<(u32, usize), Ty>,
    /// Property names under which the model stores instances of snapshot classes.
    pub atoms: BTreeSet<u32>,
    /// Classes the region allocates itself (their objects may lack fields).
    pub ctor: BTreeSet<u32>,
    /// Return joins where local objects of a class meet: other objects returned there are
    /// imported by value (frozen copies), unless a copy was written or needed an address.
    pub ret_cls: BTreeMap<u32, u32>,
    pub ret_noimport: BTreeSet<u32>,
}

fn model_ty(m: &Model, v: AVal, cls_of: &BTreeMap<u32, (u32, u64)>) -> Ty {
    match v {
        AVal::Num => Ty::Num,
        AVal::Bool | AVal::Known(_) => Ty::Bool,
        AVal::Undef => Ty::Undef,
        AVal::Null => Ty::Null,
        AVal::Obj(o) => match m.objs[o as usize].proto.and_then(|p| cls_of.get(&p)) {
            Some(&(c, req)) => Ty::Arena(c, req, NO_GRP),
            None => Ty::Heap(Hint::None),
        },
        _ => Ty::Heap(Hint::None),
    }
}

impl<'m> Gen<'m> {
    /// Classes of the instances the model saw constructed, with their fields and field types.
    pub(crate) fn setup_snaps(&mut self) {
        if std::env::var_os("IBEX_SPEC_NO_SNAP").is_some() {
            return;
        }
        let model = self.model;
        let mut cls_of: BTreeMap<u32, (u32, u64)> = BTreeMap::new();
        let mut found = Vec::new();
        for (path, insts) in model.instance_protos() {
            let mut n = None;
            for a in path {
                n = Some(self.path(n, a));
            }
            let Some(pn) = n else { continue };
            let AVal::Obj(pobj) = self.paths[pn as usize].aval else { continue };
            // Instances whose constructor the model did not follow tell nothing about fields.
            let insts: Vec<u32> = insts.into_iter().filter(|&i| model.objs[i as usize].complete).collect();
            let mut atoms: BTreeSet<u32> = BTreeSet::new();
            insts.iter().for_each(|&i| atoms.extend(model.objs[i as usize].props.keys()));
            if insts.is_empty() || atoms.len() > MAX_FIELDS {
                continue;
            }
            let cls = self.class_for(pn);
            let mut req = 0u64;
            for &a in &atoms {
                let Some(fi) = self.add_field(cls, a) else { continue };
                if insts.iter().all(|&i| model.objs[i as usize].props.contains_key(&a)) {
                    req |= 1 << fi;
                }
            }
            cls_of.insert(pobj, (cls, req));
            found.push((cls, insts));
        }
        for (cls, insts) in found {
            for fi in 0..self.classes[cls as usize].fields.len() {
                let a = self.classes[cls as usize].fields[fi];
                // An unknown value tells nothing: the builder checks the type it settles on.
                let vals = insts.iter().filter_map(|&i| model.objs[i as usize].props.get(&a)).filter(|v| **v != AVal::Unknown);
                let t = vals.fold(Ty::Bot, |t, &v| t.join(&model_ty(model, v, &cls_of)));
                if t != Ty::Bot {
                    self.snaps.ty.insert((cls, fi), t);
                }
            }
            self.snaps.cls.insert(cls, cls_of.values().find(|v| v.0 == cls).map_or(0, |v| v.1));
        }
        // Stores into region objects of these classes must check the object is not a snapshot.
        let cs: Vec<u32> = self.snaps.cls.keys().copied().collect();
        self.arena_frozen.extend(cs);
        for o in &model.objs {
            for (&k, &v) in &o.props {
                if matches!(model_ty(model, v, &cls_of), Ty::Arena(..)) {
                    self.snaps.atoms.insert(k);
                }
            }
        }
    }

    pub(crate) fn snaps_on(&self) -> bool {
        !self.snaps.cls.is_empty()
    }

    /// Whether reads of property `atom` from heap objects convert their result to a snapshot.
    pub(crate) fn snap_atom(&self, atom: u32) -> bool {
        self.snaps.atoms.contains(&self.model.canon(atom))
    }

    /// Whether reading `atom` from a value that may be a region object never yields one: no
    /// class field of that name may hold region objects and heap reads do not convert it.
    pub(crate) fn reads_heap(&self, atom: u32) -> bool {
        !self.snap_atom(atom)
            && (0..self.classes.len() as u32).all(|c| self.field_of(c, atom).is_none_or(|fi| !matches!(self.field_ty(c, fi), Ty::Arena(..) | Ty::Val | Ty::Bot)))
    }

    /// `v` with a snapshot replaced by its heap origin, for a deferred write.
    pub(crate) fn canon(&self, v: String, t: &Ty) -> String {
        if self.snaps_on() && t.may_be_arena() { format!("spec_canon(cx, {v})") } else { v }
    }

    /// Method call `obj.atom(args)` on a value that may be a snapshot: switch over the classes
    /// whose prototype holds the method, with a typed receiver in each case, joining at the
    /// returned merge key; the caller lowers the call for other values and joins there too.
    /// `None` when no class has the method.
    pub(crate) fn snap_call(
        &mut self,
        f: &mut Frame,
        pc: usize,
        recv: (&str, &Ty),
        atom: u32,
        args: &[(String, Ty)],
    ) -> Option<u32> {
        if !self.snaps_on() || *recv.1 != Ty::Val {
            return None;
        }
        let mut cands = Vec::new();
        for cls in 0..self.classes.len() as u32 {
            if self.field_of(cls, atom).is_some() {
                continue;
            }
            let proto = self.classes[cls as usize].proto_node;
            let n = self.path(Some(proto), atom);
            if let Expect::Fn(fid) = self.paths[n as usize].expect {
                cands.push((cls, n, fid));
            }
        }
        if cands.is_empty() || cands.len() > MAX_SWITCH {
            return None;
        }
        let mk = self.frame_key(f.key, pc, u32::MAX - 2);
        let v = recv.0;
        self.emit(&format!("if (SPEC_IS_ARENA({v})) {{ uint32_t sc = spec_cls(cx, {v});"));
        for &(cls, n, fid) in &cands {
            self.note_eager(n);
            let present = if self.snaps.ctor.contains(&cls) { 0 } else { self.snaps.cls.get(&cls).copied().unwrap_or(0) };
            self.emit(&format!("if (sc == {cls}u) {{"));
            if let Some((e, t)) = self.inline_call(f, pc | 0x4000_0000, fid, (v.to_string(), Ty::Arena(cls, present, NO_GRP)), args) {
                self.merge_into(mk, &e, &t);
            }
            self.emit("}");
        }
        self.bail();
        self.emit("}");
        Some(mk)
    }

    /// A value returned to join `k`: a heap or region object meeting local objects of its class
    /// there is imported into the join's merge site (as nested fields import), so the locals
    /// need no address; `None` after bailing.
    /// @ref LLP 0033#5-scene-snapshots — imports at return joins
    pub(crate) fn ret_import(&mut self, k: u32, e: &str, t: Ty) -> Option<(String, Ty)> {
        if let Ty::Local(_, c, _) = t {
            match self.snaps.ret_cls.get(&k) {
                None => {
                    self.snaps.ret_cls.insert(k, c);
                    self.unstable = true;
                }
                Some(&c0) if c0 != c => self.unnest(u32::MAX, k as usize),
                _ => {}
            }
            return Some((e.to_string(), t));
        }
        let c = match self.snaps.ret_cls.get(&k) {
            Some(&c) if !self.snaps.ret_noimport.contains(&k) && matches!(t, Ty::Heap(_) | Ty::Val | Ty::Arena(..)) && !matches!(t, Ty::Arena(c2, ..) if c2 != c) => c,
            _ => return Some((e.to_string(), t)),
        };
        let rs = self.site_id(0x8000_0000 | k, 0, 0xC000);
        if self.held_by_callers(rs) || self.cur_snap.iter().any(|t| matches!(t, Ty::Local(s, ..) if *s == rs)) || self.escaped.contains(&rs) {
            return Some((e.to_string(), t));
        }
        let bits = match t {
            Ty::Heap(_) => self.import_heap(rs, c, e)?,
            _ => self.import_arena(rs, c, e, t == Ty::Val)?,
        };
        self.frozen.insert(rs, (u32::MAX, k as usize));
        if self.ret_merge.insert(k) {
            self.unstable = true;
        }
        Some((String::new(), Ty::Local(rs, c, bits)))
    }

    /// Snapshot classes that get a builder.
    fn snap_built(&self) -> Vec<(u32, u64)> {
        self.snaps.cls.iter().map(|(c, r)| (*c, *r)).collect()
    }

    /// Own-property Pic4 slots the builders use.
    pub(crate) fn snap_pics(&self) -> usize {
        self.snap_built().iter().map(|(c, _)| self.classes[*c as usize].fields.len()).sum::<usize>().max(1)
    }

    /// Emit the snapshot table lookup and one builder per snapshot class.
    pub(crate) fn emit_snaps(&self, out: &mut String) {
        let p = &self.prefix;
        let on = self.snaps_on();
        let mut pics = 0u32;
        let mut builders = String::new();
        let mut dispatch = String::new();
        for (cls, req) in self.snap_built() {
            let proto = self.classes[cls as usize].proto_node;
            let nf = self.classes[cls as usize].fields.len();
            let mut body = format!(
                "static uint64_t {p}_snapc{cls}(SpecCx *cx, uint64_t v, uint32_t d) {{\n    uint32_t n = ibex_spec_own_count(cx->vm, v), sz = SPEC_HDR + 8u * {nf}u, po;\n    if (!n || cx->cap < cx->top + sz + SPEC_SNAP_RESERVE) return v;\n    uint32_t off = cx->cap - sz, pr = 0u, c = 0u; uint8_t *p = cx->arena + off; int k; uint64_t f, x;\n    memcpy(&po, cx->cage + (uint32_t)v + 12, 4);\n    uint64_t w0 = ((uint64_t){cls}u << 32) | (UINT64_C(1) << 48), w1 = po, w2 = (uint32_t)v;\n    memcpy(p, &w0, 8); memcpy(p + 8, &w1, 8); memcpy(p + 16, &w2, 8); cx->cap = off;\n"
            );
            let mut ok = true;
            for fi in 0..nf {
                let atom = self.classes[cls as usize].fields[fi];
                let conv = match self.field_ty(cls, fi) {
                    Ty::Num => "if (f >= FIRST_TAG_BITS) return v; x = f;".to_string(),
                    Ty::Bool => "if (f != ETAG_TRUE && f != ETAG_FALSE) return v; x = f;".to_string(),
                    Ty::Undef => "if (f != ETAG_UNDEFINED) return v; x = f;".to_string(),
                    Ty::Null => "if (f != ETAG_NULL) return v; x = f;".to_string(),
                    Ty::Heap(_) => "x = f;".to_string(),
                    Ty::Arena(c2, ..) => format!("x = {p}_snap(cx, f, d + 1u); if (!SPEC_IS_ARENA(x) || spec_cls(cx, x) != {c2}u) return v;"),
                    Ty::Val | Ty::Bot => format!("x = {p}_snap(cx, f, d + 1u);"),
                    _ => {
                        ok = false;
                        break;
                    }
                };
                let _ = writeln!(
                    body,
                    "    k = spec_probe(cx, v, {atom}u, &cx->pics[SPEC_SNAP_PIC0 + {pics}u], 1u, &f); if (!k) return v;\n    if (k == 1) {{ c++; {conv} memcpy(p + SPEC_HDR + {}u, &x, 8); pr |= {}u; }}",
                    8 * fi,
                    1u64 << fi
                );
                pics += 1;
            }
            if !ok {
                // The Pic4 slots stay reserved; the class just never gets a snapshot.
                continue;
            }
            let _ = writeln!(body, "    if (c + 1u != n || (pr & {req}u) != {req}u) return v;\n    memcpy(p, &pr, 4);\n    return SPEC_ATAG | off;\n}}");
            builders.push_str(&body);
            let _ = writeln!(
                dispatch,
                "        if ((cx->pok[{proto}] ? (q = cx->pv[{proto}], 1) : {p}_sp{proto}(cx, &q)) && q == pv) r = {p}_snapc{cls}(cx, v, d); else"
            );
        }
        let _ = writeln!(out, "static uint64_t {p}_snap(SpecCx *cx, uint64_t v, uint32_t d);");
        out.push_str(&builders);
        let _ = writeln!(
            out,
            r#"/* Snapshot of heap object `v` for this region invocation (LLP 0033 §5), or `v` itself. */
static __attribute__((noinline)) uint64_t {p}_snap(SpecCx *cx, uint64_t v, uint32_t d) {{
    if ((v & PTAG_MASK) != PTAG_OBJECT || !{on} || spec_snap_off) return v;
    uint64_t key = cx->ep | (uint32_t)v; uint32_t h = ((uint32_t)v >> 3), j;
    for (j = 0; j < 8u; j++) {{
        const SpecSnapE *e = &spec_snaps[(h + j) & (SPEC_NSNAP - 1u)];
        if (e->key == key) return e->val;
        if ((e->key >> 32) != (cx->ep >> 32)) break;
    }}
    if (j == 8u) return v;
    uint64_t r = v;
    const uint8_t *o = cx->cage + (uint32_t)v; uint32_t m, po; memcpy(&m, o, 4); memcpy(&po, o + 12, 4);
    if ((m & 0xffu) == CELL_OBJECT && d < {MAX_SNAP_DEPTH}u && !spec_hwritten(cx, v)) {{
        uint64_t pv = PTAG_OBJECT | (uint64_t)po, q; (void)pv; (void)q;
{dispatch}        {{}}
    }}
    for (j = 0; j < 8u; j++) {{
        SpecSnapE *e = &spec_snaps[(h + j) & (SPEC_NSNAP - 1u)];
        if (e->key == key) return e->val;
        if ((e->key >> 32) != (cx->ep >> 32)) {{ e->key = key; e->val = r; return r; }}
    }}
    /* No slot: a second snapshot of `v` could appear later, so keep the heap object. */
    return v;
}}
/* `spec_get_memo`, converting the value read into a snapshot before memoizing it. */
static inline __attribute__((always_inline)) int {p}_get_snap(SpecCx *cx, uint64_t ov, uint32_t atom, Pic4 *pic, uint32_t site, uint64_t *out) {{
    SpecMemo *m = &cx->memo[site * 4u + (((uint32_t)ov >> 3) & 3u)];
    uint64_t key = cx->ep | (uint32_t)ov;
    int obj = (ov & PTAG_MASK) == PTAG_OBJECT;
    if (__builtin_expect(obj && m->key == key, 1)) {{ *out = m->val; return 1; }}
    if (!spec_get_site(cx, ov, atom, pic, out)) return 0;
    *out = {p}_snap(cx, *out, 0u);
    if (obj) {{ m->key = key; m->val = *out; }}
    return 1;
}}
/* `spec_get_idx_memo`, converting the element into a snapshot before memoizing it. */
static inline __attribute__((always_inline)) int {p}_idx_snap(SpecCx *cx, uint64_t ov, double kd, uint32_t site, uint64_t *out) {{
    int ok = (ov & PTAG_MASK) == PTAG_OBJECT && kd >= 0.0 && kd < 4294967295.0 && (double)(uint32_t)kd == kd;
    uint64_t idx = ok ? (uint64_t)(uint32_t)kd : 0u;
    SpecIMemo *m = &cx->imemo[site * 4u + ((uint32_t)idx & 3u)];
    uint64_t key = cx->ep | (uint32_t)ov;
    if (__builtin_expect(ok && m->key == key && m->idx == idx, 1)) {{ *out = m->val; return 1; }}
    if (!spec_get_idx(cx, ov, kd, out)) return 0;
    *out = {p}_snap(cx, *out, 0u);
    if (ok) {{ m->key = key; m->idx = idx; m->val = *out; }}
    return 1;
}}
/* Whether heap object `v` has a snapshot in this invocation (a deferred write to it must bail). */
static inline int {p}_snapped(SpecCx *cx, uint64_t v) {{
    uint64_t key = cx->ep | (uint32_t)v;
    for (uint32_t j = 0; j < 8u; j++) {{
        const SpecSnapE *e = &spec_snaps[(((uint32_t)v >> 3) + j) & (SPEC_NSNAP - 1u)];
        if (e->key == key) return SPEC_IS_ARENA(e->val);
        if ((e->key >> 32) != (cx->ep >> 32)) return 0;
    }}
    return 0;
}}"#,
            on = u8::from(on)
        );
    }
}
