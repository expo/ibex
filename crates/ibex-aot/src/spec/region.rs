//! Speculative region compiler: a multi-pass abstract interpreter over bytecode that emits C.
//!
//! Every pass re-emits all regions using the block entry types, inline-frame return types
//! and class layouts recorded by the previous pass, and records what this pass saw. The
//! first pass whose observations match its inputs is the output. Calls to known functions
//! are inlined (recursion becomes a typed clone), `new` of a known constructor allocates a
//! region-local object, and anything the region cannot do without side effects or without
//! a guess it can check becomes `goto L_bail`: the generic code then re-runs the whole call.
//!
//! @ref LLP 0033#4-the-region-compiler — multi-pass emission and bail-by-re-execution

use super::model::{AVal, Model};
use super::ty::{Hint, NO_GRP, Store, Ty, conv};
use crate::analyze::{DecodedOp, FuncAnalysis};
use ibex_bc::ModuleView;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fmt::Write;

mod clone;
mod nest;
mod ops;
mod snap;

pub(crate) const MAX_PASSES: usize = 128;
const MAX_INLINE_DEPTH: usize = 12;
const MAX_INLINE_INSTS: usize = 24_000;
/// Larger callees become shared typed clones instead of being copied into every caller.
const MAX_INLINE_BYTES: u32 = 400;
pub(crate) const MAX_FIELDS: usize = 32;

/// What a path node's value must be, checked once when the node is filled.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Expect {
    Any,
    Fn(u32),
    Native(u32),
}

#[derive(Clone, Debug)]
pub(crate) struct PathNode {
    /// `None` = the global object.
    pub parent: Option<u32>,
    pub atom: u32,
    pub aval: AVal,
    pub expect: Expect,
    /// Closure own properties the runtime creates lazily (`prototype`, `name`, `length`).
    pub implicit: bool,
}

#[derive(Clone, Debug)]
pub(crate) struct ClassInfo {
    pub proto_node: u32,
    pub fields: Vec<u32>,
    pub field_ty: Vec<Ty>,
}

#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub(crate) struct CloneSig {
    pub fn_id: u32,
    pub tys: Vec<TyKey>,
}

/// Hashable projection of a clone parameter type.
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub(crate) enum TyKey {
    Num,
    Bool,
    Undef,
    Null,
    Heap,
    Arena(u32, u64),
    Val,
    /// A local object passed by value (fields as C arguments); the clone never mutates it.
    Obj(u32),
}

impl TyKey {
    fn of(t: &Ty) -> Option<TyKey> {
        Some(match t {
            Ty::Num => TyKey::Num,
            Ty::Bool => TyKey::Bool,
            Ty::Undef => TyKey::Undef,
            Ty::Null => TyKey::Null,
            Ty::Heap(_) => TyKey::Heap,
            // Field presence is re-checked inside clones; keeping it would multiply variants.
            Ty::Arena(c, _, _) => TyKey::Arena(*c, 0),
            Ty::Val => TyKey::Val,
            _ => return None,
        })
    }
    fn ty(&self) -> Ty {
        match self {
            TyKey::Num => Ty::Num,
            TyKey::Bool => Ty::Bool,
            TyKey::Undef => Ty::Undef,
            TyKey::Null => Ty::Null,
            TyKey::Heap => Ty::Heap(Hint::None),
            TyKey::Arena(c, p) => Ty::Arena(*c, *p, NO_GRP),
            TyKey::Val => Ty::Val,
            TyKey::Obj(_) => Ty::Bot,
        }
    }
}

#[derive(Default, Clone, PartialEq, Debug)]
struct Obs {
    blocks: HashMap<(u32, usize), Vec<Ty>>,
    rets: HashMap<u32, Ty>,
    clone_rets: HashMap<u32, Ty>,
    field_tys: HashMap<(u32, usize), Ty>,
    /// Field storage types of local (scalar-replaced) objects, by (site, field).
    local_ftys: HashMap<(u32, usize), Ty>,
    /// Fields of `this` known present at every return of a constructor frame.
    this_present: HashMap<u32, u64>,
}

pub(crate) struct Frame {
    key: u32,
    fn_id: u32,
    /// Index of the `this` pseudo-register (== `num_regs`).
    this_slot: u8,
    /// Actual argument variables (for `arguments`), typed.
    args: Vec<(String, Ty)>,
    /// Function ids of the enclosing inline frames, this one included.
    stack: Vec<u32>,
    /// `None` for a clone body (returns to C); `Some(k)` returns to inline continuation `k`.
    inline_ret: bool,
    /// Effect bails emitted directly in this frame (makes a root ineligible).
    pub effect_bails: u32,
}

pub(crate) struct Gen<'m> {
    pub model: &'m Model,
    pub view: &'m ModuleView<'m>,
    pub prefix: String,
    frame_keys: HashMap<(u32, usize, u32), u32>,
    pub paths: Vec<PathNode>,
    path_idx: HashMap<(Option<u32>, u32), u32>,
    pub classes: Vec<ClassInfo>,
    class_idx: HashMap<u32, u32>,
    /// Add-sites: (fn_id, ic, field index, class) replayed by materialization.
    pub sites: Vec<(u32, u8, u32, u32)>,
    site_idx: HashMap<(u32, u8, u32, u32), u32>,
    pub clones: Vec<CloneSig>,
    clone_idx: HashMap<CloneSig, u32>,
    /// Allocation sites by (frame key, pc), and those whose objects must live in the arena.
    local_sites: HashMap<(u32, usize, u16), u32>,
    /// Clone parameters (fn, index) a callee mutates or lets escape: callers pass the arena.
    mut_params: BTreeSet<(u32, usize)>,
    /// Parameter sites of by-value objects: site -> (fn, index).
    param_sites: HashMap<u32, (u32, usize)>,
    pub roots: BTreeSet<u32>,
    /// Path nodes every root entry fills up front (callees the region inlined and their
    /// ancestors), so uses need no per-call check.
    pub eager: BTreeSet<u32>,
    eager_next: BTreeSet<u32>,
    fn_eager: BTreeSet<u32>,
    /// Property names read from values that may be region objects of any class.
    pub vget_atoms: BTreeSet<u32>,
    /// (frame, label, register) where differing local objects meet and merge by copy.
    merge_needed: BTreeSet<(u32, usize, u16)>,
    /// Return/join keys where differing local objects merge by copy.
    ret_merge: BTreeSet<u32>,
    ret_merge_new: BTreeSet<u32>,
    /// Register types of the inline callers of the frame being emitted.
    astack: Vec<Vec<Ty>>,
    cur_snap: Vec<Ty>,
    escaped: BTreeSet<u32>,
    used_lfty: HashMap<(u32, usize), Ty>,
    read_absent: BTreeSet<(u32, usize)>,
    /// Deferred global writes: (path node, module atom).
    pub gshadow: Vec<(u32, u32)>,
    /// Deferred heap-object writes, one object per property name: (canonical atom, module atom).
    pub hshadow: Vec<(u32, u32)>,
    prev: Obs,
    next: Obs,
    unstable: bool,
    /// Heap read memo sites emitted this pass.
    pub(crate) memos: u32,
    /// Nested value fields (see `nest.rs`): fields that stopped nesting, frozen sites with the
    /// field they came from, classes imported from the heap, import Pic4 slots this pass.
    pub(crate) nest_no: BTreeSet<(u32, usize)>,
    pub(crate) frozen: BTreeMap<u32, (u32, usize)>,
    pub(crate) imported: BTreeSet<u32>,
    /// Class fields known to hold objects of a class by value.
    pub(crate) nest_vc: BTreeMap<(u32, usize), u32>,
    /// Classes whose arena objects may be frozen (copied into locals): their stores check.
    pub(crate) arena_frozen: BTreeSet<u32>,
    /// Sites that may hold an imported heap object (others have no origin to consult).
    pub(crate) may_og: BTreeSet<u32>,
    pub(crate) imports: u32,
    pub(crate) snaps: snap::Snaps,
    /// Frame key and pc of the instruction being lowered.
    pub(crate) cur_pc: (u32, usize),
    /// Arena field reads and clone calls emitted so far (a constructor that adds none reads
    /// none of its object's fields before storing them).
    pub(crate) field_reads: u64,
    /// Arena allocation sites whose constructor stores these fields first: presence at birth.
    pub(crate) born_present: BTreeMap<u32, u64>,
    // Per C function being emitted.
    /// Presence bits stored into one arena object by consecutive `PutById`s, not yet marked.
    pend_mark: Option<(String, u64)>,
    body: String,
    vars: BTreeSet<(String, &'static str)>,
    tmp: u32,
    inline_insts: usize,
    /// Frame key of the most recent `inline_call`.
    last_inline: u32,
    /// Property name of the callee being lowered (for name-based candidates).
    pub callee_atom: Option<u32>,
    /// Function id of the next polymorphic call's callee, already loaded (memoized per receiver).
    pub(crate) pre_fid: Option<String>,
    frame_args_map: HashMap<u32, Vec<(String, Ty)>>,
    /// State or type each label / join point committed to in this pass.
    used_blocks: HashMap<(u32, usize), Vec<Ty>>,
    /// Per C function: cache path values in locals (off where deferred writes drop paths).
    local_paths: bool,
    local_keys: BTreeSet<String>,
    marks: BTreeSet<String>,
    ics_used: BTreeSet<u32>,
    cur_op: String,
    cur_clone: u32,
    /// Invariant heap loads: (clone, parent node or param index | 1<<31, canonical atom) -> node.
    inv_nodes: HashMap<(u32, u32, u32), u32>,
    /// Loads under each inlined frame's heap parameter (reset when the frame is entered).
    inv_frame: HashMap<u32, BTreeSet<u32>>,
    inv_root: HashMap<u32, u32>,
    inval_here: bool,
    inval_clones: BTreeSet<u32>,
    used_rets: HashMap<u32, Ty>,
    /// Root effect bails per clone (root clones are entries).
    pub clone_effects: Vec<u32>,
    pub clone_bodies: Vec<String>,
    /// Clones that contain a `new`, and (caller, callee) pairs of clones.
    clone_allocs: BTreeSet<u32>,
    clone_calls: BTreeSet<(u32, u32)>,
    pub(super) reuse: Vec<super::reuse::Plan>,
    pub(super) record: BTreeSet<u32>,
    pub(super) cached: BTreeSet<u32>,
}

pub(super) fn ctype(s: Store) -> &'static str {
    match s {
        Store::D => "double",
        Store::B => "int",
        _ => "uint64_t",
    }
}

fn var(fk: u32, r: &str, s: Store) -> String {
    let k = match s {
        Store::D => 'd',
        Store::B => 'b',
        _ => 'v',
    };
    format!("x{fk}_{r}{k}")
}

impl<'m> Gen<'m> {
    /// Representation in which clone `cid` writes its result.
    pub(super) fn ret_store(&self, cid: u32) -> Store {
        self.prev.clone_rets.get(&cid).map_or(Store::V, Ty::store)
    }

    pub(crate) fn new(model: &'m Model, view: &'m ModuleView<'m>, prefix: &str) -> Gen<'m> {
        let mut g = Gen {
            model,
            view,
            prefix: prefix.to_string(),
            frame_keys: HashMap::new(),
            paths: Vec::new(),
            path_idx: HashMap::new(),
            classes: Vec::new(),
            class_idx: HashMap::new(),
            sites: Vec::new(),
            site_idx: HashMap::new(),
            clones: Vec::new(),
            clone_idx: HashMap::new(),
            local_sites: HashMap::new(),
            merge_needed: BTreeSet::new(),
            ret_merge: BTreeSet::new(),
            ret_merge_new: BTreeSet::new(),
            astack: Vec::new(),
            cur_snap: Vec::new(),
            mut_params: BTreeSet::new(),
            param_sites: HashMap::new(),
            roots: BTreeSet::new(),
            eager: BTreeSet::new(),
            eager_next: BTreeSet::new(),
            fn_eager: BTreeSet::new(),
            vget_atoms: BTreeSet::new(),
            escaped: BTreeSet::new(),
            used_lfty: HashMap::new(),
            read_absent: BTreeSet::new(),
            gshadow: Vec::new(),
            hshadow: Vec::new(),
            prev: Obs::default(),
            next: Obs::default(),
            unstable: false,
            memos: 0,
            nest_no: BTreeSet::new(),
            frozen: BTreeMap::new(),
            imported: BTreeSet::new(),
            nest_vc: BTreeMap::new(),
            arena_frozen: BTreeSet::new(),
            may_og: BTreeSet::new(),
            imports: 0,
            snaps: snap::Snaps::default(),
            cur_pc: (0, 0),
            field_reads: 0,
            born_present: BTreeMap::new(),
            pend_mark: None,
            body: String::new(),
            vars: BTreeSet::new(),
            tmp: 0,
            inline_insts: 0,
            last_inline: u32::MAX,
            callee_atom: None,
            pre_fid: None,
            frame_args_map: HashMap::new(),
            used_blocks: HashMap::new(),
            local_paths: false,
            local_keys: BTreeSet::new(),
            marks: BTreeSet::new(),
            ics_used: BTreeSet::new(),
            cur_op: String::new(),
            cur_clone: 0,
            inv_nodes: HashMap::new(),
            inv_frame: HashMap::new(),
            inv_root: HashMap::new(),
            inval_here: false,
            inval_clones: BTreeSet::new(),
            used_rets: HashMap::new(),
            clone_effects: Vec::new(),
            clone_bodies: Vec::new(),
            clone_allocs: BTreeSet::new(),
            clone_calls: BTreeSet::new(),
            reuse: Vec::new(),
            record: BTreeSet::new(),
            cached: BTreeSet::new(),
        };
        g.setup_snaps();
        g
    }

    /// Clones that create objects themselves or through a clone they call.
    pub(crate) fn allocating_clones(&self) -> BTreeSet<u32> {
        let mut all = self.clone_allocs.clone();
        loop {
            let callers: Vec<u32> = self.clone_calls.iter().filter(|(a, b)| all.contains(b) && !all.contains(a)).map(|c| c.0).collect();
            if callers.is_empty() {
                return all;
            }
            all.extend(callers);
        }
    }

    /// Clone used as the entry of root `fn_id` (all parameters are heap values).
    pub(crate) fn root_clone(&mut self, fn_id: u32) -> u32 {
        let n = self.fa(fn_id).map_or(0, |fa| fa.meta.num_params as usize);
        let sig = CloneSig { fn_id, tys: vec![TyKey::Heap; n + 1] };
        if let Some(&c) = self.clone_idx.get(&sig) {
            self.roots.insert(c);
            return c;
        }
        let c = self.clones.len() as u32;
        self.clones.push(sig.clone());
        self.clone_idx.insert(sig, c);
        self.roots.insert(c);
        c
    }

    pub(crate) fn debug_unstable(&self) -> String {
        format!(
            "clones={} paths={} classes={} blocks={} rets={} esc={} mut={} merge={} fields={:?}",
            self.clones.len(),
            self.paths.len(),
            self.classes.len(),
            self.prev.blocks.len(),
            self.prev.rets.len(),
            self.escaped.len(),
            self.mut_params.len(),
            self.merge_needed.len(),
            self.classes.iter().map(|c| c.fields.len()).collect::<Vec<_>>()
        )
    }

    /// Path node of property `atom` on the prototype of class `cls`, if created.
    pub(crate) fn proto_path(&self, cls: u32, atom: u32) -> Option<u32> {
        let proto = self.classes[cls as usize].proto_node;
        self.path_idx.get(&(Some(proto), self.model.canon(atom))).copied()
    }

    pub(crate) fn field_of(&self, cls: u32, atom: u32) -> Option<usize> {
        self.field_index(cls, atom)
    }

    /// One emission pass over every clone; `true` once the pass used exactly what it saw.
    pub(crate) fn pass(&mut self) -> bool {
        let escaped_before = (self.escaped.len(), self.ret_merge.len(), self.merge_needed.len() + self.nest_no.len() + self.nest_vc.len());
        let (esc0, merges0) = (self.escaped.clone(), self.merge_needed.len());
        self.unstable = false;
        self.memos = 0;
        self.imports = 0;
        self.next = Obs::default();
        self.used_blocks.clear();
        self.used_rets.clear();
        self.used_lfty.clear();
        self.ret_merge_new.clear();
        self.read_absent.clear();
        self.clone_bodies.clear();
        self.reuse.clear();
        self.clone_effects.clear();
        self.clone_allocs.clear();
        self.clone_calls.clear();
        let mut i = 0;
        while i < self.clones.len() {
            self.emit_clone(i as u32);
            i += 1;
        }
        let mut changed = false;
        let next = std::mem::take(&mut self.next);
        merge_tys(&mut self.prev.rets, next.rets, &mut changed);
        merge_tys(&mut self.prev.clone_rets, next.clone_rets, &mut changed);
        merge_tys(&mut self.prev.field_tys, next.field_tys, &mut changed);
        let en = std::mem::take(&mut self.eager_next);
        self.eager.extend(en);
        merge_tys(&mut self.prev.local_ftys, next.local_ftys, &mut changed);
        for (k, v) in next.blocks {
            match self.prev.blocks.get_mut(&k) {
                Some(old) => {
                    let j: Vec<Ty> = old.iter().zip(&v).map(|(a, b)| a.join(b)).collect();
                    if j != *old {
                        *old = j;
                        changed = true;
                    }
                }
                None => {
                    self.prev.blocks.insert(k, v);
                    changed = true;
                }
            }
        }
        for (k, v) in next.this_present {
            let e = self.prev.this_present.entry(k).or_insert_with(|| {
                changed = true;
                v
            });
            if *e & v != *e {
                *e &= v;
                changed = true;
            }
        }
        if (self.escaped.len(), self.ret_merge.len(), self.merge_needed.len() + self.nest_no.len() + self.nest_vc.len()) != escaped_before {
            // Joins with now-escaped locals widened types for good: observe again from scratch.
            // A new merge site's transient joins may have escaped locals spuriously: retry them.
            if self.merge_needed.len() > merges0 {
                self.escaped = esc0;
            }
            self.prev = Obs::default();
            return false;
        }
        // Types from earlier passes may name objects that now live in the arena.
        let esc = self.escaped.clone();
        let scrub = |t: &mut Ty| {
            if let Ty::Local(site, cls, _) = *t
                && esc.contains(&site)
            {
                *t = Ty::Arena(cls, 0, NO_GRP);
            }
        };
        self.prev.blocks.values_mut().flatten().for_each(scrub);
        self.prev.rets.values_mut().for_each(scrub);
        self.prev.local_ftys.values_mut().for_each(scrub);
        !self.unstable && !changed
    }

    fn fa(&self, fn_id: u32) -> Option<&'m FuncAnalysis> {
        self.model.analyses.get(fn_id as usize).and_then(|a| a.as_ref())
    }

    fn str_of(&self, sid: u32) -> String {
        self.view.string_to_rust(sid).unwrap_or_default()
    }

    // ---------------------------------------------------------------- paths & classes

    pub(crate) fn path(&mut self, parent: Option<u32>, atom: u32) -> u32 {
        let key_atom = self.model.canon(atom);
        if let Some(&n) = self.path_idx.get(&(parent, key_atom)) {
            return n;
        }
        let parent_aval = parent.map_or(AVal::Obj(self.model.global), |p| self.paths[p as usize].aval);
        let name = self.str_of(atom);
        let mut aval = self.model.get(parent_aval, atom);
        let parent_is_fn = self.model.fn_of(parent_aval).is_some();
        if parent_is_fn && name == "apply" {
            aval = AVal::Native(132);
        }
        let expect = match aval {
            AVal::Native(b) => Expect::Native(b),
            v => self.model.fn_of(v).map_or(Expect::Any, Expect::Fn),
        };
        let implicit = parent_is_fn && matches!(name.as_str(), "prototype" | "name" | "length");
        let n = self.paths.len() as u32;
        self.paths.push(PathNode { parent, atom, aval, expect, implicit });
        self.path_idx.insert((parent, key_atom), n);
        // Deferred writes emitted earlier in this pass did not know this path could go stale.
        if self.hshadow.iter().any(|h| h.0 == key_atom) || parent.is_some_and(|p| self.gshadow.iter().any(|g| g.0 == p)) {
            self.unstable = true;
        }
        n
    }

    fn class_for(&mut self, proto_node: u32) -> u32 {
        if let Some(&c) = self.class_idx.get(&proto_node) {
            return c;
        }
        let c = self.classes.len() as u32;
        self.classes.push(ClassInfo { proto_node, fields: Vec::new(), field_ty: Vec::new() });
        self.class_idx.insert(proto_node, c);
        c
    }

    fn field_index(&self, cls: u32, atom: u32) -> Option<usize> {
        let a = self.model.canon(atom);
        self.classes[cls as usize].fields.iter().position(|&x| x == a)
    }

    fn add_field(&mut self, cls: u32, atom: u32) -> Option<usize> {
        if let Some(i) = self.field_index(cls, atom) {
            return Some(i);
        }
        let c = &mut self.classes[cls as usize];
        if c.fields.len() >= MAX_FIELDS {
            return None;
        }
        c.fields.push(self.model.canon(atom));
        c.field_ty.push(Ty::Bot);
        // Reads emitted earlier in this pass treated `atom` as a prototype property.
        self.unstable = true;
        Some(c.fields.len() - 1)
    }

    fn field_ty(&self, cls: u32, fi: usize) -> Ty {
        let t = self.prev.field_tys.get(&(cls, fi)).cloned().unwrap_or(Ty::Bot);
        self.snaps.ty.get(&(cls, fi)).map_or(t.clone(), |m| t.join(m))
    }

    fn note_field_ty(&mut self, cls: u32, fi: usize, t: &Ty) {
        let t = match t {
            Ty::Arena(c, _, _) => Ty::Arena(*c, 0, NO_GRP),
            Ty::Heap(_) => Ty::Heap(Hint::None),
            x => x.clone(),
        };
        let e = self.next.field_tys.entry((cls, fi)).or_insert(Ty::Bot);
        *e = e.join(&t);
    }

    fn site(&mut self, fn_id: u32, ic: u8, fi: u32, cls: u32) -> Option<u32> {
        if let Some(&s) = self.site_idx.get(&(fn_id, ic, fi, cls)) {
            return Some(s);
        }
        let s = self.sites.len() as u32;
        self.sites.push((fn_id, ic, fi, cls));
        self.site_idx.insert((fn_id, ic, fi, cls), s);
        Some(s)
    }

    // ---------------------------------------------------------------- emission helpers

    fn decl(&mut self, name: &str, s: Store) {
        if s != Store::None {
            self.vars.insert((name.to_string(), ctype(s)));
        }
    }

    pub(crate) fn fresh(&mut self, s: Store) -> String {
        self.tmp += 1;
        let n = format!("t{}", self.tmp);
        self.decl(&n, s);
        n
    }

    pub(crate) fn emit(&mut self, s: &str) {
        self.body.push_str(s);
        self.body.push('\n');
    }

    /// Emit the presence bits of consecutive arena stores as one mark.
    pub(crate) fn flush_mark(&mut self) {
        if let Some((o, bits)) = self.pend_mark.take() {
            self.emit(&format!("spec_mark(cx, {o}, {bits}u);"));
        }
    }

    pub(crate) fn bail(&mut self) {
        self.emit("SPEC_BAIL;");
    }

    fn reg_var(&mut self, f: &Frame, r: u8, t: &Ty) -> String {
        let s = t.store();
        let n = var(f.key, &format!("r{r}"), s);
        self.decl(&n, s);
        n
    }

    /// Forget that other registers alias `r` before `r` is overwritten.
    fn def_reg(st: &mut [Ty], r: u8) {
        let mut root: Option<u16> = None;
        for (q, t) in st.iter_mut().enumerate() {
            if let Ty::Arena(_, _, g) = t
                && *g == u16::from(r)
                && q != r as usize
            {
                match root {
                    None => {
                        root = Some(q as u16);
                        *g = NO_GRP;
                    }
                    Some(nr) => *g = nr,
                }
            }
        }
    }

    /// Assign `e` of type `t` to register `r` in frame `f`.
    pub(crate) fn set_reg(&mut self, f: &Frame, st: &mut [Ty], r: u8, e: &str, t: Ty) {
        Self::def_reg(st, r);
        let t = match t {
            Ty::Arena(c, p, _) => Ty::Arena(c, p, NO_GRP),
            x => x,
        };
        if t.store() != Store::None {
            let v = self.reg_var(f, r, &t);
            self.emit(&format!("{v} = {e};"));
        }
        st[r as usize] = t;
    }

    /// `dst = src`, remembering that both hold the same value.
    fn mov(&mut self, f: &Frame, st: &mut [Ty], dst: u8, src: u8) {
        if dst == src {
            return;
        }
        let (e, t) = self.rd(f, st, src);
        Self::def_reg(st, dst);
        let t = match t {
            Ty::Arena(c, p, g) => Ty::Arena(c, p, if g == NO_GRP { u16::from(src) } else { g }),
            x => x,
        };
        if t.store() != Store::None {
            let v = self.reg_var(f, dst, &t);
            self.emit(&format!("{v} = {e};"));
        }
        st[dst as usize] = t;
    }

    pub(crate) fn rd(&mut self, f: &Frame, st: &[Ty], r: u8) -> (String, Ty) {
        let t = st[r as usize].clone();
        let v = if t.store() == Store::None { String::new() } else { self.reg_var(f, r, &t) };
        (v, t)
    }

    /// Number view of `(e, t)`, bailing at run time if it is not a number.
    pub(crate) fn num(&mut self, e: &str, t: &Ty) -> String {
        match t {
            Ty::Num => e.to_string(),
            Ty::Bool => format!("((double)({e}))"),
            Ty::Undef => "NAN".into(),
            Ty::Null => "0.0".into(),
            Ty::Heap(_) | Ty::Val => {
                let d = self.fresh(Store::D);
                self.emit(&format!("if (__builtin_expect(!spec_num({e}, &{d}), 0)) SPEC_BAIL;"));
                d
            }
            _ => {
                self.bail();
                "0.0".into()
            }
        }
    }

    fn val(&mut self, e: &str, t: &Ty) -> Option<String> {
        if let Ty::Local(site, ..) = t {
            self.escape(*site);
            return None;
        }
        conv(e, t, &Ty::Val).filter(|_| !matches!(t, Ty::Args(_) | Ty::Bot))
    }

    /// Objects of `site` need an address from now on (next pass allocates them in the arena).
    pub(crate) fn escape(&mut self, site: u32) {
        if let Some(&(c, fi)) = self.frozen.get(&site) {
            // A copy would need an address: the field it came from stops nesting.
            self.unnest(c, fi);
        }
        if let Some(&fp) = self.param_sites.get(&site) {
            // A by-value parameter cannot escape: callers will pass an addressable object.
            if self.mut_params.insert(fp) {
                self.unstable = true;
            }
            return;
        }
        if self.escaped.insert(site) {
            self.unstable = true;
            if std::env::var_os("IBEX_SPEC_DEBUG").is_some() {
                let at = self.local_sites.iter().find(|(_, v)| **v == site).map(|(k, _)| *k);
                let fnid = at.and_then(|a| self.frame_keys.iter().find(|(_, v)| **v == a.0).map(|(k, _)| k.2));
                eprintln!("escape site {site} {at:?} fn={fnid:?} at {}", self.cur_op);
            }
        }
    }

    fn escape_ty(&mut self, t: &Ty) {
        if let Ty::Local(site, ..) = t {
            self.escape(*site);
        }
    }

    /// Storage type of local field `(site, fi)` in this pass after a store of `t`.
    fn local_target(&mut self, site: u32, fi: usize, t: &Ty) -> Option<Ty> {
        if self.read_absent.contains(&(site, fi)) {
            self.unstable = true;
        }
        let t = match t {
            Ty::Arena(c, _, _) => Ty::Arena(*c, 0, NO_GRP),
            Ty::Heap(_) => Ty::Heap(Hint::None),
            x => x.clone(),
        };
        let e = self.next.local_ftys.entry((site, fi)).or_insert(Ty::Bot);
        *e = e.join(&t);
        let joined = e.clone();
        let target = self.prev.local_ftys.get(&(site, fi)).map_or(joined.clone(), |p| p.join(&joined));
        match self.used_lfty.get(&(site, fi)) {
            Some(u) if *u == target => Some(target),
            Some(_) => {
                self.unstable = true;
                self.bail();
                None
            }
            None => {
                self.used_lfty.insert((site, fi), target.clone());
                Some(target)
            }
        }
    }

    /// Field type of `(site, fi)` fixed for this pass (used in C signatures).
    fn local_fty_commit(&mut self, site: u32, fi: usize) -> Ty {
        let t = self.local_fty(site, fi);
        self.used_lfty.entry((site, fi)).or_insert_with(|| t.clone());
        t
    }

    fn local_fty(&self, site: u32, fi: usize) -> Ty {
        self.used_lfty
            .get(&(site, fi))
            .or_else(|| self.prev.local_ftys.get(&(site, fi)))
            .cloned()
            .unwrap_or(Ty::Bot)
    }

    fn truthy(&mut self, e: &str, t: &Ty) -> String {
        match t {
            Ty::Num => format!("({e} != 0.0 && {e} == {e})"),
            Ty::Bool => e.to_string(),
            Ty::Undef | Ty::Null => "0".into(),
            Ty::Arena(..) | Ty::Local(..) | Ty::Args(_) => "1".into(),
            Ty::Str(s) => if self.str_of(*s).is_empty() { "0".into() } else { "1".into() },
            Ty::Heap(_) => format!("(int)inline_truthy(cx->vm, cx->cage, {e})"),
            Ty::Val => format!("(SPEC_IS_ARENA({e}) || inline_truthy(cx->vm, cx->cage, {e}))"),
            Ty::Bot => "0".into(),
        }
    }

    // ---------------------------------------------------------------- state merging

    /// Whether `pc` is the target of a backward jump in `fn_id`.
    fn is_loop_head(&self, fn_id: u32, pc: usize) -> bool {
        let Some(fa) = self.fa(fn_id) else { return false };
        let n = fa.insts.len();
        fa.insts.iter().enumerate().any(|(i, inst)| {
            crate::analyze::op_normal_succs(inst.op, i, n, &fa.pc_to_idx)
                .into_iter()
                .flatten()
                .any(|j| j <= i && fa.insts[j].pc == pc)
        })
    }

    fn incoming(&mut self, f: &Frame, pc: usize, st: &[Ty]) {
        self.incoming_edge(f, pc, st, false);
    }

    /// Property name an invariant load node was read with (0 for clone inputs).
    pub(crate) fn inv_atom(&self, n: u32) -> Option<u32> {
        self.inv_nodes.iter().find(|(_, v)| **v == n).map(|(k, _)| k.2).filter(|a| *a != 0)
    }

    pub(crate) fn inv_node(&mut self, cid: u32, parent: u32, atom: u32) -> u32 {
        let n = self.inv_nodes.len() as u32;
        let id = *self.inv_nodes.entry((cid, parent, atom)).or_insert(n);
        if id == n
            && let Some(&root) = self.inv_root.get(&parent)
        {
            // A load under an inlined frame's parameter: frame entries emitted earlier in this
            // pass did not reset it yet.
            self.inv_root.insert(id, root);
            self.inv_frame.entry(root).or_default().insert(id);
            self.unstable = true;
        }
        id
    }

    /// Copy local object `src` into the variables of site `dst` (same class); `false` after bailing.
    fn copy_local(&mut self, src: u32, dst: u32, cls: u32) -> bool {
        self.copy_obj(src, dst, cls, 0)
    }

    /// Whether a caller frame still holds local object `site`.
    fn held_by_callers(&self, site: u32) -> bool {
        self.astack.iter().flatten().any(|t| matches!(t, Ty::Local(s, ..) if *s == site))
    }

    /// Allocation site (`reg == u16::MAX`) or merge site of register `reg` at label `pc`.
    fn site_id(&mut self, fk: u32, pc: usize, reg: u16) -> u32 {
        let n = self.local_sites.len() as u32;
        *self.local_sites.entry((fk, pc, reg)).or_insert(n)
    }

    fn incoming_edge(&mut self, f: &Frame, pc: usize, st_in: &[Ty], back: bool) {
        // Dead registers carry nothing; local objects arriving at a label are copied into the
        // label's merge site for that register, so loops and joins keep them scalar.
        let live = self.fa(f.fn_id).map(|fa| fa.live_in_at_pc(pc));
        let is_live = |r: usize| r == f.this_slot as usize || live.is_none_or(|l| r > 255 || l.contains(r as u8));
        let mut st2 = st_in.to_vec();
        for (r, t) in st2.iter_mut().enumerate() {
            if !is_live(r) {
                *t = Ty::Bot;
            }
        }
        let seen: Option<Vec<Ty>> = self.used_blocks.get(&(f.key, pc)).or_else(|| self.prev.blocks.get(&(f.key, pc))).cloned();
        let mut done: Vec<u32> = Vec::new();
        for r in 0..st2.len() {
            let Ty::Local(src, cls, p) = st2[r] else { continue };
            if done.contains(&src) {
                continue;
            }
            let group: Vec<usize> = (0..st2.len()).filter(|&q| matches!(st2[q], Ty::Local(s2, ..) if s2 == src)).collect();
            let rep = group[0];
            if !group.iter().any(|&q| self.merge_needed.contains(&(f.key, pc, q as u16))) {
                // Another edge brought something else here: next pass merges through a copy.
                if let Some(other) = seen.as_ref().map(|v| v[rep].clone())
                    && other != Ty::Bot
                    && !matches!(other, Ty::Local(s2, ..) if s2 == src)
                {
                    for &q in &group {
                        self.merge_needed.insert((f.key, pc, q as u16));
                    }
                    self.unstable = true;
                }
                done.push(src);
                continue;
            }
            let ms = self.site_id(f.key, pc, rep as u16);
            done.push(src);
            if src == ms {
                continue;
            }
            let clobbers = (0..st2.len()).any(|q| matches!(st2[q], Ty::Local(s2, ..) if s2 == ms));
            if clobbers || self.escaped.contains(&ms) {
                self.escape(src);
                self.bail();
                return;
            }
            if !self.copy_local(src, ms, cls) {
                return;
            }
            for &q in &group {
                if let Ty::Local(_, _, pq) = st2[q] {
                    st2[q] = Ty::Local(ms, cls, pq & p | pq);
                }
            }
        }
        let st = &st2[..];
        if !back && self.is_loop_head(f.fn_id, pc) {
            // Remember the arena top on loop entry so the back edge can drop the iteration's objects.
            let m = format!("m{}_{pc}", f.key);
            self.marks.insert(m.clone());
            self.emit(&format!("{m} = cx->top;"));
        }
        let key = (f.key, pc);
        let joined: Vec<Ty> = match self.next.blocks.get(&key) {
            Some(old) => old.iter().zip(st).map(|(a, b)| a.join(b)).collect(),
            None => st.to_vec(),
        };
        let target: Vec<Ty> = match self.prev.blocks.get(&key) {
            Some(p) => p.iter().zip(&joined).map(|(a, b)| a.join(b)).collect(),
            None => joined.clone(),
        };
        self.next.blocks.insert(key, joined);
        let target = match self.used_blocks.get(&key) {
            Some(u) if *u == target => target,
            Some(_) => {
                // An earlier edge or the label already committed to a narrower state.
                self.unstable = true;
                self.bail();
                return;
            }
            None => {
                self.used_blocks.insert(key, target.clone());
                target
            }
        };
        for (r, (from, to)) in st.iter().zip(&target).enumerate() {
            if *from == Ty::Bot {
                continue;
            }
            if matches!(from, Ty::Local(..)) && !matches!(to, Ty::Local(..)) {
                self.escape_ty(from);
                self.bail();
                return;
            }
            if to.store() == Store::None || from.store() == to.store() {
                continue;
            }
            let fe = if from.store() == Store::None { String::new() } else { self.reg_var(f, r as u8, from) };
            match conv(&fe, from, to) {
                Some(e) => {
                    let tv = self.reg_var(f, r as u8, to);
                    self.emit(&format!("{tv} = {e};"));
                }
                None => self.bail(),
            }
        }
    }

    fn jump(&mut self, f: &Frame, pc: usize, target: usize, st: &[Ty]) {
        let back = target <= pc;
        if back {
            self.emit("if (__builtin_expect(fl + cx->fuel + 1u >= cx->fuel_cap, 0) && !spec_fuel_more(cx)) SPEC_BAIL; fl++;");
            // No register reaches a region object here, so the iteration's objects are garbage.
            let live = self.fa(f.fn_id).map(|fa| fa.live_in_at_pc(target));
            // Local objects reach the arena through their fields; caller frames may hold older
            // objects the iteration stored into.
            let reaches = |t: &Ty| match t {
                Ty::Local(s, cls, _) => self.local_reaches(*s, *cls, 0),
                t => t.may_be_arena() || matches!(t, Ty::Args(_)),
            };
            let holds = |r: usize, t: &Ty| reaches(t) && (r == f.this_slot as usize || live.is_none_or(|l| r > 255 || l.contains(r as u8)));
            if !st.iter().enumerate().any(|(r, t)| holds(r, t)) && !self.astack.iter().flatten().any(reaches) {
                // Marks start at the function's own arena top, so an unset mark frees nothing older.
                self.marks.insert(format!("m{}_{target}", f.key));
                self.emit(&format!("cx->top = m{}_{target};", f.key));
            }
        }
        self.incoming_edge(f, target, st, back);
        self.emit(&format!("goto L{}_{target};", f.key));
    }

    fn cond_jump(&mut self, f: &Frame, pc: usize, cond: &str, target: usize, st: &[Ty]) {
        self.emit(&format!("if ({cond}) {{"));
        self.jump(f, pc, target, st);
        self.emit("}");
    }

    // ---------------------------------------------------------------- frames

    /// Emit a clone body for `sig` into its own C function string.
    pub(crate) fn emit_clone(&mut self, cid: u32) {
        self.reuse.push(Default::default());
        let sig = self.clones[cid as usize].clone();
        let Some(fa) = self.fa(sig.fn_id) else { return };
        self.body.clear();
        self.vars.clear();
        self.tmp = 0;
        self.inline_insts = 0;
        self.pend_mark = None;
        self.local_keys.clear();
        self.marks.clear();
        self.fn_eager.clear();
        self.ics_used.clear();
        self.inval_here = false;
        self.local_paths = !self.inval_clones.contains(&cid);
        self.cur_clone = cid;
        let key = self.frame_key(u32::MAX, cid as usize, sig.fn_id);
        let nregs = usize::from(fa.meta.num_regs);
        let nparams = fa.meta.num_params as usize;
        let mut f = Frame { key, fn_id: sig.fn_id, this_slot: nregs as u8, args: Vec::new(), stack: vec![sig.fn_id], inline_ret: false, effect_bails: 0 };
        let mut st = vec![Ty::Undef; nregs + 1];
        let mut params = String::new();
        for (i, k) in sig.tys.iter().enumerate() {
            let r = if i == 0 { nregs } else { i - 1 };
            if let TyKey::Obj(cls) = *k {
                let ps = self.site_id(key, 0, 0xF000 + i as u16);
                self.param_sites.insert(ps, (sig.fn_id, i));
                for (suf, lv, t) in self.leaves(ps, cls, true) {
                    let ct = t.map_or(if suf.ends_with("pr") { "uint32_t" } else { "uint64_t" }, |t| ctype(t.store()));
                    self.reuse[cid as usize].inputs.push((format!("p{i}{suf}"), ct));
                    let _ = write!(params, ", {ct} p{i}{suf}");
                    self.emit(&format!("{lv} = p{i}{suf};"));
                }
                if r < nparams || i == 0 {
                    st[r] = Ty::Local(ps, cls, 0);
                }
                continue;
            }
            let t = k.ty();
            let s = t.store();
            if s != Store::None {
                self.reuse[cid as usize].inputs.push((format!("p{i}"), ctype(s)));
                let _ = write!(params, ", {} p{i}", ctype(s));
            }
            if i > 0 {
                f.args.push((format!("p{i}"), t.clone()));
            }
            let t = if matches!(t, Ty::Heap(_)) {
                // Clone inputs never change inside the C function: loads from them can be cached.
                let n = self.inv_node(cid, (1u32 << 31) | i as u32, 0);
                Ty::Heap(Hint::Inv(n))
            } else {
                t
            };
            if r < nparams || i == 0 {
                let v = self.reg_var(&f, r as u8, &t);
                if s != Store::None {
                    self.emit(&format!("{v} = p{i};"));
                }
                st[r] = t;
            }
        }
        let ret = self.prev.clone_rets.get(&cid).cloned().unwrap_or(Ty::Bot);
        let rs = if ret.store() == Store::None { Store::V } else { ret.store() };
        let outs = match ret {
            Ty::Local(rsite, cls, _) => {
                self.reuse[cid as usize].outputs.push(("opr".into(), "uint32_t"));
                let mut o = String::from(", uint32_t *opr");
                for fi in 0..self.classes[cls as usize].fields.len() {
                    let ft = self.local_fty_commit(rsite, fi);
                    if ft.store() != Store::None {
                        self.reuse[cid as usize].outputs.push((format!("of{fi}"), ctype(ft.store())));
                        let _ = write!(o, ", {} *of{fi}", ctype(ft.store()));
                    }
                }
                o
            }
            _ => {
                self.reuse[cid as usize].outputs.push(("out".into(), ctype(rs)));
                format!(", {} *out", ctype(rs))
            }
        };
        self.reuse[cid as usize].params = format!("{params}{outs}");
        self.emit("uint32_t fl = 0;");
        self.frame_body(&mut f, fa, st, Some(cid));
        let mut out = String::new();
        let p = &self.prefix;
        let _ = writeln!(out, "static __attribute__((noinline)) int {p}_sc{cid}(SpecCx *restrict cx{params}{outs}) {{");
        for (n, t) in &self.vars {
            let _ = writeln!(out, "    {t} {n};");
        }
        for k in &self.local_keys {
            let _ = writeln!(out, "    int {k} = 0;");
        }
        for m in &self.marks {
            let _ = writeln!(out, "    uint32_t {m} = cx->top;");
        }
        // The extra validity byte shares the path table's lifetime and
        // invalidation. Publish only after every required path succeeded.
        let grouped = self.fn_eager.len() >= 4;
        if grouped {
            let _ = writeln!(out, "    if (__builtin_expect(!cx->pok[SPEC_NP + {cid}u], 0)) {{");
        }
        for n in &self.fn_eager {
            let _ = writeln!(out, "    if (__builtin_expect(!cx->pok[{n}], 0)) {{ uint64_t _v; if (!{p}_sp{n}(cx, &_v)) return 0; }}");
        }
        if grouped {
            let _ = writeln!(out, "    cx->pok[SPEC_NP + {cid}u] = 1; }}");
        }
        for fid in &self.ics_used {
            let _ = writeln!(out, "    Pic4 *const I{fid} = cx->vm->funcs[{fid}u].ics;");
        }
        if self.inval_here && self.inval_clones.insert(cid) {
            self.unstable = true;
        }
        out.push_str(&self.body);
        let _ = writeln!(out, "L_bail: return 0;\n}}\n");
        if self.clone_bodies.len() <= cid as usize {
            self.clone_bodies.resize(cid as usize + 1, String::new());
            self.clone_effects.resize(cid as usize + 1, 0);
        }
        self.clone_bodies[cid as usize] = out;
        self.clone_effects[cid as usize] = f.effect_bails;
    }

    fn frame_key(&mut self, parent: u32, pc: usize, fn_id: u32) -> u32 {
        let n = self.frame_keys.len() as u32;
        *self.frame_keys.entry((parent, pc, fn_id)).or_insert(n)
    }

    /// Walk `fa` in bytecode order. `clone` is `Some(id)` for a clone body (returns to C).
    fn frame_body(&mut self, f: &mut Frame, fa: &'m FuncAnalysis, entry: Vec<Ty>, clone: Option<u32>) {
        let mut cur = Some(entry);
        if fa.label_pcs.contains(&0) {
            let st = cur.take().unwrap();
            self.incoming(f, 0, &st);
        }
        for (idx, inst) in fa.insts.iter().enumerate() {
            let pc = inst.pc;
            if fa.label_pcs.contains(&pc) {
                self.flush_mark();
                if let Some(st) = cur.take() {
                    self.incoming(f, pc, &st);
                }
                self.emit(&format!("L{}_{pc}:;", f.key));
                let key = (f.key, pc);
                cur = self.used_blocks.get(&key).or_else(|| self.prev.blocks.get(&key)).cloned();
                match &cur {
                    Some(c) => {
                        self.used_blocks.entry(key).or_insert_with(|| c.clone());
                    }
                    None => self.bail(),
                }
            }
            let Some(st) = cur.as_mut() else { continue };
            self.inline_insts += 1;
            self.cur_snap.clone_from(st);
            if std::env::var_os("IBEX_SPEC_DEBUG").is_some() {
                self.cur_op = format!("k{} f{} {}: {:?}", f.key, f.fn_id, pc, inst.op);
            }
            if std::env::var_os("IBEX_SPEC_TYPES").is_some() {
                self.emit(&format!("/* f{} {}: {:?} {:?} */", f.fn_id, pc, inst.op, st));
            } else {
                self.emit(&format!("/* f{} {}: {:?} */", f.fn_id, pc, inst.op));
            }
            if !self.lower(f, fa, idx, st, clone) {
                // Unsupported cases may stop without a jump. Never run into the next label.
                self.bail();
                cur = None;
            }
        }
    }

    /// Return from frame `f` with value `(e, t)`.
    fn ret(&mut self, f: &Frame, e: &str, t: Ty, clone: Option<u32>, st_this: Ty) {
        if let Some(cid) = clone.filter(|_| !f.inline_ret) {
            let t = if t == Ty::Bot { Ty::Undef } else { t };
            let entry = self.next.clone_rets.entry(cid).or_insert(Ty::Bot);
            *entry = entry.join(&t);
            let target = self.prev.clone_rets.get(&cid).cloned().unwrap_or(Ty::Bot);
            if let Ty::Local(site, cls, _) = t {
                // By-value results carry no origin: an imported copy goes through the arena.
                let by_value = !self.roots.contains(&cid) && !self.param_sites.contains_key(&site) && !self.may_og.contains(&site);
                let fits = target == Ty::Bot || matches!(target, Ty::Local(s2, ..) if s2 == site);
                if !by_value || !fits {
                    self.escape(site);
                    self.bail();
                    return;
                }
                if target == Ty::Bot {
                    self.unstable = true;
                    self.bail();
                    return;
                }
                if (0..self.classes[cls as usize].fields.len()).any(|fi| matches!(self.local_fty(site, fi), Ty::Local(..))) {
                    // shortcut: no by-value returns of objects with nested fields; flatten them like parameters if it matters.
                    self.escape(site);
                    self.bail();
                    return;
                }
                let mut code = format!("cx->fuel += fl; *opr = L{site}_pr;");
                for fi in 0..self.classes[cls as usize].fields.len() {
                    let ft = self.local_fty_commit(site, fi);
                    if ft.store() != Store::None {
                        let lv = var(site, &format!("f{fi}"), ft.store()).replace('x', "L");
                        self.decl(&lv, ft.store());
                        let _ = write!(code, " *of{fi} = {lv};");
                    }
                }
                self.emit(&format!("{code} return 1;"));
                return;
            }
            if t.join(&target) != target {
                self.unstable = true;
                self.bail();
                return;
            }
            let target = if target.store() == Store::None { Ty::Val } else { target };
            self.escape_ty(&t);
            match conv(e, &t, &target) {
                Some(c) => self.emit(&format!("cx->fuel += fl; *out = {c}; return 1;")),
                None => self.bail(),
            }
            return;
        }
        if let Ty::Arena(_, p, _) | Ty::Local(_, _, p) = st_this {
            let e = self.next.this_present.entry(f.key).or_insert(u64::MAX);
            *e &= p;
        }
        let Some((e, t)) = self.ret_import(f.key, e, t) else { return };
        let Some(t) = self.ret_value(f.key, t) else { return };
        let Some(target) = self.ret_target(f.key, &t) else { return };
        if target.store() != Store::None {
            let rv = var(f.key, "ret", target.store());
            self.decl(&rv, target.store());
            match conv(&e, &t, &target) {
                Some(c) => self.emit(&format!("{rv} = {c};")),
                None => self.bail(),
            }
        }
        self.emit(&format!("goto R{};", f.key));
    }

    /// Inline `fn_id` with `this` and `args`; returns the continuation's `(expr, type)` or
    /// `None` if the callee never returns.
    pub(crate) fn inline_call(
        &mut self,
        f: &mut Frame,
        pc: usize,
        fn_id: u32,
        this: (String, Ty),
        args: &[(String, Ty)],
    ) -> Option<(String, Ty)> {
        let fa = self.fa(fn_id)?;
        const BAD: u16 = ibex_bc::FUNC_FLAG_ASYNC | ibex_bc::FUNC_FLAG_GENERATOR | ibex_bc::FUNC_FLAG_CLASS_CTOR;
        if (fa.meta.flags & BAD) != 0 || !fa.handlers.is_empty() {
            self.bail();
            return None;
        }
        self.emit("fl++;");
        let recursive = f.stack.iter().filter(|&&x| x == fn_id).count() >= 2 || (f.stack.contains(&fn_id) && fa.meta.code_len > MAX_INLINE_BYTES);
        if recursive || fa.meta.code_len > MAX_INLINE_BYTES || f.stack.len() >= MAX_INLINE_DEPTH || self.inline_insts > MAX_INLINE_INSTS {
            return self.clone_call(f, pc, fn_id, this, args);
        }
        let key = self.frame_key(f.key, pc, fn_id);
        let nregs = usize::from(fa.meta.num_regs);
        let mut child = Frame {
            key,
            fn_id,
            this_slot: nregs as u8,
            args: Vec::new(),
            stack: f.stack.iter().copied().chain([fn_id]).collect(),
            inline_ret: true,
            effect_bails: 0,
        };
        let mut st = vec![Ty::Undef; nregs + 1];
        let this_t = match this.1 {
            Ty::Arena(c, p, _) => Ty::Arena(c, p, NO_GRP),
            x => x,
        };
        if this_t.store() != Store::None {
            let tv = self.reg_var(&child, nregs as u8, &this_t);
            self.emit(&format!("{tv} = {};", this.0));
        }
        st[nregs] = this_t;
        let nparams = fa.meta.num_params as usize;
        let mut avs = Vec::new();
        for (i, (e, t)) in args.iter().enumerate() {
            let t = match t {
                Ty::Arena(c, p, _) => Ty::Arena(*c, *p, NO_GRP),
                x => x.clone(),
            };
            let s = t.store();
            let av = var(key, &format!("a{i}"), s);
            self.decl(&av, s);
            if s != Store::None {
                self.emit(&format!("{av} = {e};"));
            }
            avs.push((av.clone(), t.clone()));
            if i < nparams {
                let rv = self.reg_var(&child, i as u8, &t);
                if s != Store::None {
                    self.emit(&format!("{rv} = {av};"));
                }
                st[i] = t.clone();
            }
        }
        // Heap parameters keep their value for this frame instance: cache loads from them.
        // @ref LLP 0033#4-the-region-compiler — per-frame invariant loads
        let slots = std::iter::once(nregs).chain(0..nparams.min(args.len()));
        for (k, slot) in slots.enumerate().take(64) {
            if st[slot] == Ty::Heap(Hint::None) {
                let root = self.inv_node(self.cur_clone, 0x4000_0000 | ((key << 6) & 0x3fff_ffc0) | k as u32, 0);
                self.inv_root.insert(root, root);
                let resets: Vec<u32> = self.inv_frame.get(&root).map(|s| s.iter().copied().collect()).unwrap_or_default();
                for d in resets {
                    self.local_keys.insert(format!("J{d}"));
                    self.emit(&format!("J{d} = 0;"));
                }
                st[slot] = Ty::Heap(Hint::Inv(root));
            }
        }
        self.frame_args_map.insert(key, avs.clone());
        child.args = avs;
        let snap = self.cur_snap.clone();
        self.astack.push(snap.clone());
        self.frame_body(&mut child, fa, st, None);
        self.astack.pop();
        self.cur_snap = snap;
        self.emit(&format!("R{key}:;"));
        self.last_inline = key;
        let rt = self.used_rets.get(&key).cloned()?;
        if rt == Ty::Bot {
            return None;
        }
        let e = if rt.store() == Store::None { String::new() } else { var(key, "ret", rt.store()) };
        Some((e, rt))
    }

    pub(crate) fn frame_args(&self, k: u32) -> Option<Vec<(String, Ty)>> {
        self.frame_args_map.get(&k).cloned()
    }

    pub(crate) fn reset_last_inline(&mut self) {
        self.last_inline = u32::MAX;
    }

    pub(crate) fn last_this_present(&self) -> Option<u64> {
        self.next.this_present.get(&self.last_inline).copied()
    }

    pub(crate) fn merge_key(&mut self, f: &Frame, pc: usize) -> u32 {
        self.frame_key(f.key, pc, u32::MAX - 1)
    }

    /// Type every return into join point `k` converts to in this pass; `None` after bailing.
    /// `t`, renamed into the return merge site of `k` when differing objects meet there.
    fn ret_value(&mut self, k: u32, t: Ty) -> Option<Ty> {
        let Ty::Local(src, cls, p) = t else { return Some(t) };
        if !self.ret_merge.contains(&k) {
            return Some(t);
        }
        let rs = self.site_id(0x8000_0000 | k, 0, 0xC000);
        if src == rs {
            return Some(t);
        }
        // Copying into `rs` must not clobber an earlier object of `rs` some caller still holds.
        let clobbers = self.held_by_callers(rs) || self.cur_snap.iter().any(|t| matches!(t, Ty::Local(s2, ..) if *s2 == rs));
        if self.held_by_callers(src) || clobbers || self.escaped.contains(&rs) {
            self.escape(src);
            self.bail();
            return None;
        }
        if !self.copy_local(src, rs, cls) {
            return None;
        }
        Some(Ty::Local(rs, cls, p))
    }

    fn ret_target(&mut self, k: u32, t: &Ty) -> Option<Ty> {
        let r = self.ret_target_inner(k, t);
        if let (Ty::Local(..), Some(tt)) = (t, &r)
            && tt != t
            && !matches!(tt, Ty::Local(s, ..) if matches!(t, Ty::Local(s2, ..) if s2 == s))
        {
            if self.ret_merge.insert(k) || self.ret_merge_new.contains(&k) {
                // Differing objects meet here: next pass copies them into one merge site.
                self.ret_merge_new.insert(k);
                self.unstable = true;
            } else {
                self.escape_ty(t);
            }
        }
        r
    }

    fn ret_target_inner(&mut self, k: u32, t: &Ty) -> Option<Ty> {
        let entry = self.next.rets.entry(k).or_insert(Ty::Bot);
        *entry = entry.join(t);
        let joined = entry.clone();
        let target = self.prev.rets.get(&k).map_or(joined.clone(), |p| p.join(&joined));
        match self.used_rets.get(&k) {
            Some(u) if *u == target => Some(target),
            Some(_) => {
                self.unstable = true;
                self.bail();
                None
            }
            None => {
                self.used_rets.insert(k, target.clone());
                Some(target)
            }
        }
    }

    /// Route a value to the join point `mk` of a polymorphic call.
    pub(crate) fn merge_into(&mut self, mk: u32, e: &str, t: &Ty) {
        let Some(t) = self.ret_value(mk, t.clone()) else { return };
        let t = &t;
        let Some(target) = self.ret_target(mk, t) else { return };
        if target.store() != Store::None {
            let rv = var(mk, "ret", target.store());
            self.decl(&rv, target.store());
            match conv(e, t, &target) {
                Some(c) => self.emit(&format!("{rv} = {c};")),
                None => self.bail(),
            }
        }
        self.emit(&format!("goto M{mk};"));
    }

    pub(crate) fn merged(&mut self, mk: u32) -> Option<(String, Ty)> {
        let t = self.used_rets.get(&mk).cloned()?;
        if t == Ty::Bot {
            return None;
        }
        let e = if t.store() == Store::None { String::new() } else { var(mk, "ret", t.store()) };
        Some((e, t))
    }

}

fn merge_tys<K: std::hash::Hash + Eq>(prev: &mut HashMap<K, Ty>, next: HashMap<K, Ty>, changed: &mut bool) {
    for (k, v) in next {
        match prev.get_mut(&k) {
            Some(old) => {
                let j = old.join(&v);
                if j != *old {
                    *old = j;
                    *changed = true;
                }
            }
            None => {
                prev.insert(k, v);
                *changed = true;
            }
        }
    }
}
