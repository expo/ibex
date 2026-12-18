//! Closed-world hint model for speculative regions.
//!
//! A flow-insensitive abstract run of the module's top-level script (following calls a few
//! levels deep) records which object literal, closure or builtin each global access path holds
//! once setup is done. The model is only a source of hints: every fact a region relies on is
//! re-checked at run time, so a wrong hint costs a bail-out, never a wrong result.
//!
//! @ref LLP 0033#2-hints-from-a-closed-world-model — hints, not proofs

use crate::analyze::{DecodedOp, FuncAnalysis, analyze_function, op_use_def};
use ibex_bc::{LiteralConst, ModuleView};
use std::collections::{BTreeMap, BTreeSet};

/// Abstract value of the hint model.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum AVal {
    Unknown,
    /// Abstract object (literal, closure, constructed instance, namespace).
    Obj(u32),
    /// Builtin native function by `BuiltinId`.
    Native(u32),
    Str(u32),
    Num,
    Undef,
    Null,
    Bool,
    Known(bool),
    /// Result of `typeof`, by name.
    Type(&'static str),
    /// The running frame's actual arguments (`arguments` / rest array from 0).
    Args,
    /// Some property of object `o` under an unknown key (`src[key]`).
    Props(u32),
}

#[derive(Default, Debug)]
pub(crate) struct AObj {
    pub fn_id: Option<u32>,
    pub props: BTreeMap<u32, AVal>,
    pub proto: Option<u32>,
    /// Constructed by `new` whose constructor ran to the end within the depth limit.
    pub complete: bool,
    /// Object-literal template keys by slot (for `PutOwnBySlot`).
    tmpl_keys: Vec<u32>,
}

pub(crate) struct Model {
    pub objs: Vec<AObj>,
    pub global: u32,
    /// Every closure stored under a property key anywhere in the module (name-based CHA).
    pub key_fns: BTreeMap<u32, BTreeSet<u32>>,
    pub str_ids: BTreeMap<String, u32>,
    /// Module string id -> first string id with the same contents (atoms and strings repeat).
    canon: Vec<u32>,
    pub analyses: Vec<Option<FuncAnalysis>>,
    /// A call was skipped at the depth limit since this was last cleared.
    cut: bool,
    /// Functions the abstract run entered.
    ran: BTreeSet<u32>,
}

const MATH_FNS: &[(&str, u32)] = &[
    ("abs", 90), ("floor", 91), ("ceil", 92), ("round", 93), ("trunc", 94), ("min", 95), ("max", 96),
    ("sqrt", 97), ("pow", 98), ("sin", 99), ("cos", 100), ("log", 101), ("exp", 102),
];

impl Model {
    pub(crate) fn build(view: &ModuleView<'_>) -> Model {
        let nf = view.header.num_functions;
        let analyses: Vec<Option<FuncAnalysis>> = (0..nf).map(|id| analyze_function(view, id).ok()).collect();
        let mut str_ids = BTreeMap::new();
        let mut canon = Vec::new();
        for id in 0..view.header.num_strings {
            canon.push(match view.string_to_rust(id) {
                Some(s) => *str_ids.entry(s).or_insert(id),
                None => id,
            });
        }
        let mut m = Model { objs: Vec::new(), global: 0, key_fns: BTreeMap::new(), str_ids, canon, analyses, cut: false, ran: BTreeSet::new() };
        m.global = m.new_obj(None);
        // `Object.extend = ...` style helpers hang off the global `Object`.
        if let Some(&obj_sid) = m.str_ids.get("Object") {
            let o = m.new_obj(None);
            m.objs[m.global as usize].props.insert(obj_sid, AVal::Obj(o));
        }
        if let Some(&math_sid) = m.str_ids.get("Math") {
            let math = m.new_obj(None);
            for &(name, bid) in MATH_FNS {
                if let Some(&sid) = m.str_ids.get(name) {
                    m.objs[math as usize].props.insert(sid, AVal::Native(bid));
                }
            }
            m.objs[m.global as usize].props.insert(math_sid, AVal::Obj(math));
        }
        m.collect_key_fns(view);
        let entry = view.header.entry_func;
        let g = AVal::Obj(m.global);
        m.run(view, entry, g, &[], 0);
        // Benchmark harnesses call their workload through closures the run does not follow:
        // also run global functions without parameters it never entered.
        let globals: Vec<AVal> = m.objs[m.global as usize].props.values().copied().collect();
        for v in globals {
            if let Some(f) = m.fn_of(v)
                && !m.ran.contains(&f)
                && m.analyses.get(f as usize).and_then(|a| a.as_ref()).is_some_and(|fa| fa.meta.num_params == 0)
            {
                m.run(view, f, g, &[], 1);
            }
        }
        m
    }

    fn new_obj(&mut self, fn_id: Option<u32>) -> u32 {
        self.objs.push(AObj { fn_id, ..AObj::default() });
        (self.objs.len() - 1) as u32
    }

    pub(crate) fn sid(&self, s: &str) -> Option<u32> {
        self.str_ids.get(s).copied()
    }

    pub(crate) fn canon(&self, sid: u32) -> u32 {
        self.canon.get(sid as usize).copied().unwrap_or(sid)
    }

    fn put(&mut self, o: u32, atom: u32, v: AVal) {
        let k = self.canon(atom);
        self.objs[o as usize].props.insert(k, v);
    }

    /// Property `atom` of `v`, following abstract prototypes.
    pub(crate) fn get(&self, v: AVal, atom: u32) -> AVal {
        let atom = self.canon(atom);
        let AVal::Obj(mut o) = v else { return AVal::Unknown };
        let is_fn = self.objs[o as usize].fn_id.is_some();
        for _ in 0..16 {
            let obj = &self.objs[o as usize];
            if let Some(&p) = obj.props.get(&atom) {
                return p;
            }
            match obj.proto {
                Some(p) => o = p,
                None => break,
            }
        }
        if is_fn && Some(atom) == self.sid("apply").map(|a| self.canon(a)) {
            return AVal::Native(132);
        }
        AVal::Unknown
    }

    fn type_name(&self, v: AVal) -> Option<&'static str> {
        match v {
            AVal::Undef => Some("undefined"),
            AVal::Obj(o) if self.objs[o as usize].fn_id.is_some() => Some("function"),
            AVal::Obj(_) | AVal::Null => Some("object"),
            AVal::Num => Some("number"),
            _ => None,
        }
    }

    /// Whether a branch on equal strings or on `typeof` is taken, when its inputs are known.
    fn string_branch(&self, view: &ModuleView<'_>, op: DecodedOp, regs: &[AVal]) -> Option<bool> {
        use ibex_bc::spec::{TYPEOF_TAG_IS_OBJECT, TYPEOF_TAG_NEGATE, typeof_tag};
        let r = |x: u8| regs[x as usize];
        match op {
            DecodedOp::JStrictEq { a, b, .. } => same_string(view, r(a), r(b)),
            DecodedOp::JStrictNeq { a, b, .. } => same_string(view, r(a), r(b)).map(|same| !same),
            DecodedOp::JTypeOf { src, tag, .. } if tag & !TYPEOF_TAG_NEGATE != TYPEOF_TAG_IS_OBJECT => {
                let is = typeof_tag(self.type_name(r(src))?) == Some(tag & !TYPEOF_TAG_NEGATE);
                Some(is == (tag & TYPEOF_TAG_NEGATE == 0))
            }
            _ => None,
        }
    }

    pub(crate) fn fn_of(&self, v: AVal) -> Option<u32> {
        match v {
            AVal::Obj(o) => self.objs[o as usize].fn_id,
            _ => None,
        }
    }

    /// Prototypes of constructed instances reachable from the global object, with the property
    /// path to each and its instances (objects used as prototypes themselves are left out).
    pub(crate) fn instance_protos(&self) -> Vec<(Vec<u32>, Vec<u32>)> {
        // Prototypes: of an object, or held by a function's `prototype` property.
        let proto_sid = self.sid("prototype").map(|a| self.canon(a));
        let mut is_proto: BTreeSet<u32> = self.objs.iter().filter_map(|o| o.proto).collect();
        for o in self.objs.iter().filter(|o| o.fn_id.is_some()) {
            if let Some(AVal::Obj(p)) = proto_sid.and_then(|k| o.props.get(&k)) {
                is_proto.insert(*p);
            }
        }
        let mut insts: BTreeMap<u32, Vec<u32>> = BTreeMap::new();
        for (i, o) in self.objs.iter().enumerate() {
            if let Some(p) = o.proto
                && !is_proto.contains(&(i as u32))
                && o.fn_id.is_none()
            {
                insts.entry(p).or_default().push(i as u32);
            }
        }
        // Shortest property path from the global object to every object (breadth first).
        let mut via: BTreeMap<u32, (u32, u32)> = BTreeMap::new();
        let mut frontier = vec![self.global];
        for _ in 0..6 {
            let mut next = Vec::new();
            for o in frontier {
                for (&k, v) in &self.objs[o as usize].props {
                    if let AVal::Obj(c) = *v
                        && c != self.global
                        && !via.contains_key(&c)
                    {
                        via.insert(c, (o, k));
                        next.push(c);
                    }
                }
            }
            frontier = next;
        }
        let mut out = Vec::new();
        for (p, is) in insts {
            let mut path = Vec::new();
            let mut cur = p;
            while cur != self.global {
                let Some(&(par, k)) = via.get(&cur) else { break };
                path.push(k);
                cur = par;
            }
            if cur == self.global && !path.is_empty() {
                path.reverse();
                out.push((path, is));
            }
        }
        out
    }

    fn collect_key_fns(&mut self, view: &ModuleView<'_>) {
        for fa in self.analyses.iter().flatten() {
            let mut reg_fn: BTreeMap<u8, u32> = BTreeMap::new();
            let mut reg_tmpl: BTreeMap<u8, u16> = BTreeMap::new();
            for inst in &fa.insts {
                match inst.op {
                    DecodedOp::NewClosure { dst, fn_id, .. } | DecodedOp::NewClosure1 { dst, fn_id, .. } => {
                        reg_fn.insert(dst, u32::from(fn_id));
                        reg_tmpl.remove(&dst);
                        continue;
                    }
                    DecodedOp::NewObjectWithBuffer { dst, tid } => {
                        reg_tmpl.insert(dst, tid);
                        reg_fn.remove(&dst);
                        continue;
                    }
                    DecodedOp::PutOwnBySlot { obj, slot, val } => {
                        if let (Some(&tid), Some(&f)) = (reg_tmpl.get(&obj), reg_fn.get(&val))
                            && let Some(t) = view.obj_template(tid)
                            && let Some(&(key, _)) = t.get(slot as usize)
                        {
                            let key = self.canon(key);
                            self.key_fns.entry(key).or_default().insert(f);
                        }
                        continue;
                    }
                    DecodedOp::PutById { val, atom, .. } => {
                        if let Some(&f) = reg_fn.get(&val) {
                            let key = self.canon(u32::from(atom));
                            self.key_fns.entry(key).or_default().insert(f);
                        }
                        continue;
                    }
                    _ => {}
                }
                let (_, defs) = op_use_def(inst.op, fa.meta.num_regs);
                for r in 0..=255u8 {
                    if defs.contains(r) {
                        reg_fn.remove(&r);
                        reg_tmpl.remove(&r);
                    }
                }
            }
        }
    }

    /// Flow-insensitive abstract run of `fn_id`; returns the first known return value.
    fn run(&mut self, view: &ModuleView<'_>, fn_id: u32, this: AVal, args: &[AVal], depth: u32) -> AVal {
        let Some(fa) = self.analyses.get(fn_id as usize).and_then(|a| a.as_ref()) else { return AVal::Unknown };
        self.ran.insert(fn_id);
        let insts = fa.insts.clone();
        let nregs = fa.meta.num_regs;
        let nparams = fa.meta.num_params as usize;
        let mut regs = vec![AVal::Undef; usize::from(nregs).max(1)];
        for (i, r) in regs.iter_mut().enumerate().take(nparams) {
            *r = args.get(i).copied().unwrap_or(AVal::Undef);
        }
        let mut ret = AVal::Unknown;
        let pc_idx: BTreeMap<usize, usize> = insts.iter().enumerate().map(|(i, x)| (x.pc, i)).collect();
        let mut i = 0usize;
        while i < insts.len() {
            let inst = &insts[i];
            i += 1;
            let op = inst.op;
            // Follow forward jumps whose condition is known; never loop.
            let fwd = |t: usize| pc_idx.get(&t).copied().filter(|&j| j > i - 1);
            let taken = self.string_branch(view, op, &regs);
            match op {
                DecodedOp::Jmp { target } | DecodedOp::Jmp32 { target } => {
                    if let Some(j) = fwd(target) {
                        i = j;
                    }
                    continue;
                }
                DecodedOp::JTrue { cond, target } | DecodedOp::JFalse { cond, target } => {
                    let want = matches!(op, DecodedOp::JTrue { .. });
                    if let AVal::Known(b) = regs[cond as usize]
                        && b == want
                        && let Some(j) = fwd(target)
                    {
                        i = j;
                    }
                    continue;
                }
                DecodedOp::JStrictEq { target, .. } | DecodedOp::JStrictNeq { target, .. } | DecodedOp::JTypeOf { target, .. }
                    if taken.is_some() =>
                {
                    if taken == Some(true) && let Some(j) = fwd(target) {
                        i = j;
                    }
                    continue;
                }
                _ => {
                    // `cond -> body; jmp -> exit` (a loop test): run the body once.
                    let [t, ft] = crate::analyze::op_normal_succs(op, i - 1, insts.len(), &pc_idx);
                    if let (Some(t), Some(_), Some(DecodedOp::Jmp { target } | DecodedOp::Jmp32 { target })) = (t, ft, insts.get(i).map(|x| x.op))
                        && t > i
                        && pc_idx.get(&target).is_some_and(|&e| e > t)
                    {
                        i = t;
                        continue;
                    }
                }
            }
            let r = |x: u8| regs[x as usize];
            let mut set: Option<(u8, AVal)> = None;
            match op {
                DecodedOp::Mov { dst, src } => set = Some((dst, r(src))),
                DecodedOp::LoadUndef(d) => set = Some((d, AVal::Undef)),
                DecodedOp::LoadNull(d) => set = Some((d, AVal::Null)),
                DecodedOp::LoadTrue(d) => set = Some((d, AVal::Known(true))),
                DecodedOp::LoadFalse(d) => set = Some((d, AVal::Known(false))),
                DecodedOp::TypeOf { dst, src } => {
                    set = Some((dst, self.type_name(r(src)).map_or(AVal::Unknown, AVal::Type)));
                }
                DecodedOp::Eq { dst, a, b } | DecodedOp::StrictEq { dst, a, b } => {
                    set = Some((dst, same_string(view, r(a), r(b)).map_or(AVal::Unknown, AVal::Known)));
                }
                DecodedOp::LoadZero(d)
                | DecodedOp::LoadI8 { dst: d, .. }
                | DecodedOp::LoadI32 { dst: d, .. }
                | DecodedOp::LoadConstF64 { dst: d, .. } => set = Some((d, AVal::Num)),
                DecodedOp::LoadStr { dst, sid } => set = Some((dst, AVal::Str(sid))),
                DecodedOp::LoadGlobal(d) => set = Some((d, AVal::Obj(self.global))),
                DecodedOp::LoadThis(d) => set = Some((d, this)),
                DecodedOp::GetGlobalById { dst, atom, .. } => set = Some((dst, self.get(AVal::Obj(self.global), u32::from(atom)))),
                DecodedOp::PutGlobalById { val, atom, .. } => {
                    let g = self.global;
                    self.put(g, u32::from(atom), r(val));
                }
                DecodedOp::DefineOwn { obj, key, val, .. } => {
                    if let (AVal::Obj(o), AVal::Str(k)) = (r(obj), r(key)) {
                        let k = self.canon(k);
                        // `var x;` hoisting defines `undefined`: keep an earlier real value.
                        let v = r(val);
                        let e = self.objs[o as usize].props.entry(k).or_insert(v);
                        if v != AVal::Undef {
                            *e = v;
                        }
                    }
                }
                DecodedOp::GetById { dst, obj, atom, .. } => set = Some((dst, self.get(r(obj), u32::from(atom)))),
                DecodedOp::NewRestArray { dst, start: 0 } => set = Some((dst, AVal::Args)),
                DecodedOp::CallBuiltin { dst, bid: 502, base, argc: 1 } if r(base) == AVal::Args => set = Some((dst, AVal::Args)),
                // Past 256 ICs the compiler switches constant-key accesses to by-value.
                DecodedOp::GetByVal { dst, obj, key } => {
                    let v = match (r(obj), r(key)) {
                        (o, AVal::Str(k)) => self.get(o, k),
                        (AVal::Obj(o), _) => AVal::Props(o),
                        _ => AVal::Unknown,
                    };
                    set = Some((dst, v));
                }
                DecodedOp::PutByVal { obj, key, val } => match (r(obj), r(key), r(val)) {
                    (AVal::Obj(o), AVal::Str(k), v) => self.put(o, k, v),
                    // `for (k in src) dst[k] = src[k]` copies every property (`Object.extend`).
                    (AVal::Obj(o), _, AVal::Props(s)) if o != s => {
                        let props: Vec<(u32, AVal)> = self.objs[s as usize].props.iter().map(|(k, v)| (*k, *v)).collect();
                        self.objs[o as usize].props.extend(props);
                    }
                    _ => {}
                },
                DecodedOp::PutById { obj, val, atom, .. } => {
                    if let AVal::Obj(o) = r(obj) {
                        self.put(o, u32::from(atom), r(val));
                    }
                }
                DecodedOp::NewObject { dst, .. } => set = Some((dst, AVal::Obj(self.new_obj(None)))),
                DecodedOp::NewObjectWithBuffer { dst, tid } => {
                    let o = self.new_obj(None);
                    if let Some(t) = view.obj_template(tid) {
                        for (key, c) in t {
                            let key = self.canon(key);
                            let v = match c {
                                LiteralConst::Undefined => AVal::Undef,
                                LiteralConst::Null => AVal::Null,
                                LiteralConst::Bool(_) => AVal::Bool,
                                LiteralConst::F64(_) => AVal::Num,
                                LiteralConst::Str(s) => AVal::Str(s),
                            };
                            self.objs[o as usize].props.insert(key, v);
                            self.objs[o as usize].tmpl_keys.push(key);
                        }
                    }
                    set = Some((dst, AVal::Obj(o)));
                }
                DecodedOp::PutOwnBySlot { obj, slot, val } => {
                    if let AVal::Obj(o) = r(obj)
                        && let Some(&key) = self.objs[o as usize].tmpl_keys.get(slot as usize)
                    {
                        self.objs[o as usize].props.insert(key, r(val));
                    }
                }
                DecodedOp::NewClosure { dst, fn_id, .. } | DecodedOp::NewClosure1 { dst, fn_id, .. } => {
                    set = Some((dst, AVal::Obj(self.new_obj(Some(u32::from(fn_id))))));
                }
                DecodedOp::Ret(x) => {
                    if ret == AVal::Unknown {
                        ret = r(x);
                    }
                }
                _ => {
                    if let Some((dst, mut callee, mut this_v, mut args_v)) = call_shape(op, &regs, self) {
                        if callee == AVal::Native(132) && args_v.get(1).is_none_or(|a| *a == AVal::Args) {
                            // `f.apply(recv, arguments)` forwards this frame's arguments.
                            callee = this_v;
                            this_v = args_v.first().copied().unwrap_or(AVal::Undef);
                            args_v = if args_v.len() > 1 { args.to_vec() } else { vec![] };
                        }
                        let v = match self.fn_of(callee) {
                            Some(f) if depth < 4 => self.run(view, f, this_v, &args_v, depth + 1),
                            Some(_) => {
                                self.cut = true;
                                AVal::Unknown
                            }
                            None => AVal::Unknown,
                        };
                        set = Some((dst, v));
                    } else if let DecodedOp::Construct { dst, base, argc } = op {
                        let callee = r(base);
                        let inst_o = self.new_obj(None);
                        if let AVal::Obj(p) = self.get(callee, self.sid("prototype").unwrap_or(u32::MAX)) {
                            self.objs[inst_o as usize].proto = Some(p);
                        }
                        let a: Vec<AVal> = (0..argc).map(|k| regs[usize::from(base) + 2 + usize::from(k)]).collect();
                        let mut res = AVal::Obj(inst_o);
                        let outer_cut = std::mem::take(&mut self.cut);
                        if let Some(f) = self.fn_of(callee).filter(|_| depth < 4) {
                            let rv = self.run(view, f, res, &a, depth + 1);
                            if matches!(rv, AVal::Obj(_)) {
                                res = rv;
                            }
                            self.objs[inst_o as usize].complete = !self.cut;
                        }
                        self.cut |= outer_cut;
                        set = Some((dst, res));
                    } else {
                        let (_, defs) = op_use_def(op, nregs);
                        for (d, v) in regs.iter_mut().enumerate().take(256) {
                            if defs.contains(d as u8) {
                                *v = AVal::Unknown;
                            }
                        }
                    }
                }
            }
            if let Some((d, v)) = set {
                regs[d as usize] = v;
            }

        }
        ret
    }
}

fn same_string(view: &ModuleView<'_>, a: AVal, b: AVal) -> Option<bool> {
    match (a, b) {
        (AVal::Str(x), AVal::Str(y)) => Some(view.string_to_rust(x) == view.string_to_rust(y)),
        (AVal::Type(t), AVal::Str(y)) | (AVal::Str(y), AVal::Type(t)) => Some(view.string_to_rust(y).as_deref() == Some(t)),
        _ => None,
    }
}

/// `(dst, callee, this, args)` of a call instruction, resolving `CallProp` callees in the model.
fn call_shape(op: DecodedOp, regs: &[AVal], m: &Model) -> Option<(u8, AVal, AVal, Vec<AVal>)> {
    let r = |x: u8| regs[x as usize];
    Some(match op {
        DecodedOp::Call { dst, base, argc } => {
            let a = (0..argc).map(|k| regs[usize::from(base) + 2 + usize::from(k)]).collect();
            (dst, r(base), r(base + 1), a)
        }
        DecodedOp::Call0 { dst, callee } => (dst, r(callee), AVal::Undef, vec![]),
        DecodedOp::Call1 { dst, callee, a0 } => (dst, r(callee), AVal::Undef, vec![r(a0)]),
        DecodedOp::Call2 { dst, callee, a0, a1 } => (dst, r(callee), AVal::Undef, vec![r(a0), r(a1)]),
        DecodedOp::Call3 { dst, callee, a0, a1, a2 } => (dst, r(callee), AVal::Undef, vec![r(a0), r(a1), r(a2)]),
        DecodedOp::CallThis0 { dst, callee, this_r } => (dst, r(callee), r(this_r), vec![]),
        DecodedOp::CallThis1 { dst, callee, this_r, a0 } => (dst, r(callee), r(this_r), vec![r(a0)]),
        DecodedOp::CallThis2 { dst, callee, this_r, a0, a1 } => (dst, r(callee), r(this_r), vec![r(a0), r(a1)]),
        DecodedOp::CallProp0 { dst, obj, atom, .. } => (dst, m.get(r(obj), u32::from(atom)), r(obj), vec![]),
        DecodedOp::CallProp1 { dst, obj, a0, atom, .. } => (dst, m.get(r(obj), u32::from(atom)), r(obj), vec![r(a0)]),
        DecodedOp::CallProp2 { dst, obj, a0, a1, atom, .. } => {
            (dst, m.get(r(obj), u32::from(atom)), r(obj), vec![r(a0), r(a1)])
        }
        _ => return None,
    })
}
