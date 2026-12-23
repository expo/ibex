//! @ref LLP 0037.000#3 — choose checked representations before execution.
//! Reuse the solved argument, field, capture and return edges. No hint
//! authorizes a load, a store, an unchecked call or a smaller recovery map.
use super::*;
use crate::linked::turns::{Hint, IC, REG, Samples, UV};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Copy, Eq, PartialEq, Debug)]
enum Kind {
    Value(Hint),
    Constructor(u8),
    Math,
    Returns(Hint),
    Power,
    Mixed,
}

impl Kind {
    fn merge(self, other: Self) -> Self {
        use Kind::Value;
        match (self, other) {
            (a, b) if a == b => a,
            (Value(Hint::Undefined), k) | (k, Value(Hint::Undefined)) => k,
            (Value(Hint::Double), Value(Hint::Integer))
            | (Value(Hint::Integer), Value(Hint::Double)) => Value(Hint::Double),
            // Prefer an actual view operation over a generic object case.
            // The first view kind to reach this slot wins. An array, a
            // getter or another element width still fails the live check.
            (v @ Value(Hint::View(_)), _) | (_, v @ Value(Hint::View(_))) => v,
            _ => Self::Mixed,
        }
    }
}

// Arithmetic can widen a proposed input. It never transfers a closure, an
// allocation or any of their identities along the arithmetic edge.
#[derive(Default)]
struct Arithmetic {
    users: HashMap<Id, Vec<Id>>,
    entries: HashMap<Name, bool>,
    size: usize,
}

impl Arithmetic {
    fn collect(&mut self, graph: &mut Graph, flow: &Flow<'_>) -> Option<()> {
        use Op::*;
        let f = flow.body();
        // The forward predecessor enters with its own live values. A
        // number produced on the backedge need not exist on that edge.
        let loops: BTreeSet<_> = f
            .insts
            .iter()
            .filter_map(|inst| inst.op.jump_target().filter(|&pc| pc < inst.pc))
            .collect();
        for block in flow.blocks() {
            for edge in &block.successors {
                if edge.charge || !loops.contains(&edge.target) {
                    continue;
                }
                for &(r, v) in &edge.arguments {
                    let hint = match v.origin {
                        Origin::Operation(pc) => {
                            matches!(f.insts[f.pc_to_idx[&pc]].op, LoadUndef(_))
                        }
                        Origin::Parameter(0) => u16::from(v.register) >= f.meta.num_params,
                        _ => false,
                    };
                    self.size += 1;
                    if self.size >= LIMIT {
                        return None;
                    }
                    self.entries
                        .entry(Name::Local(f.fn_id, false, edge.target, r))
                        .and_modify(|p| *p &= hint)
                        .or_insert(hint);
                }
            }
        }
        for (i, inst) in f.insts.iter().enumerate() {
            let step = flow.step(i);
            let dst = match inst.op {
                Add { dst, .. }
                | AddN { dst, .. }
                | Sub { dst, .. }
                | SubN { dst, .. }
                | Mul { dst, .. }
                | MulN { dst, .. }
                | Mod { dst, .. }
                | AddI8N { dst, .. } => dst,
                _ => continue,
            };
            let (uses, _) = crate::analyze::op_use_def(inst.op, f.meta.num_regs);
            let to = graph.id(local(f.fn_id, step.output(dst)?));
            for r in uses.iter() {
                self.size += 1;
                if self.size >= LIMIT || graph.exhausted() {
                    return None;
                }
                let from = graph.id(local(f.fn_id, step.input(r)?));
                self.users.entry(from).or_default().push(to);
            }
        }
        Some(())
    }
}

struct Values<'a> {
    program: &'a Program,
    arithmetic: Arithmetic,
    graph: &'a Graph,
    kinds: Vec<Option<Kind>>,
    pending: VecDeque<Id>,
}

impl Values<'_> {
    fn insert(&mut self, id: Id, kind: Kind) {
        let merged = self.kinds[id].map_or(kind, |old| old.merge(kind));
        if self.kinds[id] != Some(merged) {
            self.kinds[id] = Some(merged);
            self.pending.push_back(id);
        }
    }

    fn seed(&mut self, name: Name, kind: Kind) {
        if let Some(&id) = self.graph.names.get(&name) {
            self.insert(id, kind);
        }
    }

    fn initial(&mut self, view: &ModuleView<'_>, f: &FuncAnalysis) {
        use Op::*;
        for inst in &f.insts {
            let (r, kind) = match inst.op {
                NewArray { dst, .. } | NewArrayWithBuffer { dst, .. } => {
                    (dst, Kind::Value(Hint::Array))
                }
                NewObject { dst, .. }
                | NewObjectWithBuffer { dst, .. }
                | NewObjectWithProto { dst, .. } => (dst, Kind::Value(Hint::Record)),
                LoadThis(dst) => (dst, Kind::Value(Hint::Receiver)),
                LoadUndef(dst) => (dst, Kind::Value(Hint::Undefined)),
                LoadZero(dst)
                | LoadI8 { dst, .. }
                | LoadI32 { dst, .. }
                | GetLength { dst, .. }
                | BitAnd { dst, .. }
                | BitOr { dst, .. }
                | BitXor { dst, .. }
                | BitNot { dst, .. }
                | Shl { dst, .. }
                | Shr { dst, .. }
                | UShr { dst, .. }
                | AddI8N { dst, .. }
                | ShrI8 { dst, .. }
                | UShrI8 { dst, .. }
                | ShlI8 { dst, .. }
                | Mod { dst, .. }
                | BitAndI8N { dst, .. }
                | BitAndU16N { dst, .. }
                | AddN { dst, .. }
                | SubN { dst, .. }
                | Add { dst, .. }
                | Sub { dst, .. }
                | Mul { dst, .. }
                | MulN { dst, .. } => (dst, Kind::Value(Hint::Integer)),
                IncAndJLessN { ra, .. } => (ra, Kind::Value(Hint::Integer)),
                LoadConstF64 { dst, .. } | Div { dst, .. } | DivN { dst, .. } => {
                    (dst, Kind::Value(Hint::Double))
                }
                GetGlobalById { dst, atom, .. } => {
                    let k = match crate::closed_world::name(view, atom.into()) {
                        Some(b"Math") => {
                            self.seed(Name::Local(f.fn_id, true, inst.pc, dst), Kind::Math);
                            continue;
                        }
                        Some(b"Int32Array") => 5,
                        Some(b"Uint32Array") => 6,
                        Some(b"Float64Array") => 8,
                        _ => continue,
                    };
                    (dst, Kind::Constructor(k))
                }
                _ => continue,
            };
            self.seed(Name::Local(f.fn_id, true, inst.pc, r), kind);
        }
    }

    fn propagate(&mut self, view: &ModuleView<'_>) -> Option<()> {
        let mut remaining = LIMIT * 4;
        let graph = self.graph;
        while let Some(id) = self.pending.pop_front() {
            let ty = self.kinds[id]?;
            if ty == Kind::Value(Hint::Double)
                && let Some(users) = self.arithmetic.users.remove(&id)
            {
                remaining = remaining.checked_sub(users.len())?;
                for dst in users {
                    self.insert(dst, ty);
                }
            }
            let users = &graph.nodes[id].users;
            remaining = remaining.checked_sub(users.len())?;
            for &u in users {
                match (u, ty) {
                    (Use::Copy(dst), _) => self.insert(dst, ty),
                    (Use::Invoke(n), Kind::Constructor(k)) if graph.calls[n].construct => {
                        self.insert(graph.calls[n].result, Kind::Value(Hint::View(k)))
                    }
                    (Use::Invoke(n), Kind::Power) if !graph.calls[n].construct => {
                        self.insert(graph.calls[n].result, Kind::Value(Hint::Double))
                    }
                    (Use::Invoke(n), Kind::Returns(k)) if !graph.calls[n].construct => {
                        self.insert(graph.calls[n].result, Kind::Value(k))
                    }
                    (Use::Read(Key::Member(a), dst), Kind::Value(Hint::Array)) => {
                        match crate::closed_world::name(view, a) {
                            Some(
                                b"slice" | b"filter" | b"map" | b"sort" | b"reverse" | b"splice"
                                | b"concat",
                            ) => self.insert(dst, Kind::Returns(Hint::Array)),
                            Some(b"length") => self.insert(dst, Kind::Value(Hint::Integer)),
                            _ => {}
                        }
                    }
                    (Use::Read(Key::Element | Key::Index(_), dst), Kind::Value(Hint::Array)) => {
                        self.insert(dst, Kind::Value(Hint::Record))
                    }
                    (Use::Read(Key::Member(a), dst), Kind::Math) => {
                        match crate::closed_world::name(view, a) {
                            Some(b"floor" | b"ceil" | b"round" | b"trunc" | b"imul" | b"clz32") => {
                                self.insert(dst, Kind::Returns(Hint::Integer))
                            }
                            Some(b"pow") => self.insert(dst, Kind::Power),
                            Some(b"abs" | b"sqrt" | b"cos" | b"sin" | b"hypot") => {
                                self.insert(dst, Kind::Returns(Hint::Double))
                            }
                            _ => {}
                        }
                    }
                    (Use::Read(Key::Index(_) | Key::Element, dst), Kind::Value(Hint::View(k))) => {
                        self.insert(
                            dst,
                            Kind::Value(if k == 8 { Hint::Double } else { Hint::Integer }),
                        )
                    }
                    (Use::Read(Key::Member(a), dst), Kind::Value(Hint::View(k))) => {
                        match crate::closed_world::name(view, a) {
                            Some(
                                b"subarray" | b"slice" | b"fill" | b"reverse" | b"copyWithin"
                                | b"sort",
                            ) => self.insert(dst, Kind::Returns(Hint::View(k))),
                            Some(b"length") => self.insert(dst, Kind::Value(Hint::Integer)),
                            _ => {}
                        }
                    }
                    _ => {}
                }
            }
        }
        Some(())
    }

    fn lookup(&self, name: Name) -> Option<Hint> {
        let id = *self.graph.names.get(&name)?;
        if let [Source::Closure(target)] = self.graph.nodes[id].sources.as_slice() {
            return Some(Hint::Closure(*target));
        }
        let source = &self.graph.nodes[id].sources;
        if source.len() > 1 && source.iter().all(|s| matches!(s, Source::Closure(_))) {
            let mut ids = source
                .iter()
                .filter_map(|&s| match s {
                    Source::Closure(f) => Some(f),
                    _ => None,
                })
                .collect::<Vec<_>>();
            ids.sort_unstable();
            for (j, &first) in ids.iter().enumerate() {
                if let Some(key) =
                    crate::linked::turns::signature(&self.program.bodies[first as usize])
                    && ids[j + 1..].iter().any(|&n| {
                        crate::linked::turns::signature(&self.program.bodies[n as usize]).as_ref()
                            == Some(&key)
                    })
                {
                    return Some(Hint::Closure(first));
                }
            }
        }
        if self.kinds[id] == Some(Kind::Power) {
            return Some(Hint::Pow);
        }
        if let Some(Kind::Value(value)) = self.kinds[id] {
            return Some(value);
        }
        None
    }
}

pub(crate) struct Types {
    inputs: Vec<Samples>,
    headers: BTreeMap<(u32, usize), Samples>,
}

pub(crate) fn infer(view: &ModuleView<'_>, program: &mut Program) -> Option<Types> {
    let mut arithmetic = Arithmetic::default();
    let (graph, sites) =
        solve_program(view, program, |graph, flow| arithmetic.collect(graph, flow))?;
    program.apply_origins(&graph, sites);
    let mut values = Values {
        graph: &graph,
        arithmetic,
        program,
        kinds: vec![None; graph.nodes.len()],
        pending: VecDeque::new(),
    };
    for f in &program.bodies {
        values.initial(view, f);
    }
    values.propagate(view)?;
    let mut inputs = Vec::with_capacity(program.bodies.len());
    let mut headers = BTreeMap::new();
    for f in &program.bodies {
        let id = f.fn_id;
        let mut hints = Samples::new();
        for idx in 0..u8::try_from(f.meta.num_upvalues).unwrap_or(u8::MAX) {
            if let Some(h) = values.lookup(Name::Field(Source::Closure(id), Key::Capture(idx))) {
                hints.insert((id, UV, idx.into()), h);
            }
        }
        for inst in &f.insts {
            match inst.op {
                Op::GetById { dst, ic, .. } => {
                    if let Some(h) = values.lookup(Name::Local(id, true, inst.pc, dst)) {
                        hints.insert((id, IC, ic.into()), h);
                    }
                }
                Op::PutById { ic, .. } => {
                    hints.insert((id, IC, ic.into()), Hint::Integer);
                }
                _ => {}
            }
        }
        for e in &program.functions[id as usize].calls {
            if let (Some((_, ic)), Some(prediction)) = (e.site.lookup, e.prediction) {
                hints.insert((id, IC, ic.into()), Hint::Closure(prediction.id()));
            }
        }
        for inst in &f.insts {
            if let Some(pc) = inst.op.jump_target().filter(|&pc| pc < inst.pc) {
                if headers.contains_key(&(id, pc)) {
                    continue;
                }
                let start = f.pc_to_idx[&pc];
                let entry = headers.entry((id, pc)).or_insert_with(Samples::new);
                for r in f.live_in[start].iter() {
                    let key = Name::Local(id, false, pc, r);
                    let kind = if values.arithmetic.entries.get(&key) == Some(&true) {
                        Hint::Undefined
                    } else {
                        values.lookup(key).unwrap_or(Hint::Integer)
                    };
                    entry.insert((id, REG, r.into()), kind);
                }
            }
        }
        inputs.push(hints);
    }
    Some(Types { inputs, headers })
}

// Limit even unsuccessful proposals. Multiple loop headers can share a
// large body or call into the same family of helpers. No proposal needs
// information about every transitive callee.
pub(crate) struct Budget(usize);

impl Default for Budget {
    fn default() -> Self {
        Self(LIMIT)
    }
}

impl Budget {
    fn spend(&mut self, n: usize) -> Option<()> {
        self.0 = self.0.checked_sub(n)?;
        Some(())
    }
}

fn indexed(insts: &[Inst]) -> usize {
    insts
        .iter()
        .filter(|inst| {
            matches!(
                inst.op,
                Op::GetByVal { .. }
                    | Op::PutByVal { .. }
                    | Op::GetByIdx { .. }
                    | Op::PutByIdx { .. }
            )
        })
        .count()
}

impl Types {
    pub(crate) fn region(
        &self,
        graph: &Program,
        f: &FuncAnalysis,
        start: usize,
        end: usize,
        budget: &mut Budget,
    ) -> Option<(u128, Samples)> {
        let slice = &f.insts[start..=end];
        if slice.len() > 1024 {
            return None;
        }
        let header = self.headers.get(&(f.fn_id, f.insts[start].pc))?;
        budget.spend(slice.len() + header.len())?;
        let mut accesses = indexed(slice);
        let mut samples = header.clone();
        let mut seen = BTreeSet::new();
        let mut children = vec![f.fn_id];
        while let Some(id) = children.pop() {
            if !seen.insert(id) {
                continue;
            }
            if seen.len() > 16 {
                break;
            }
            if id != f.fn_id {
                let body = graph.bodies.get(id as usize)?;
                if body.insts.len() > 512 {
                    continue;
                }
                budget.spend(body.insts.len())?;
                accesses += indexed(&body.insts);
            }
            let local = self.inputs.get(id as usize)?;
            if samples.len() + local.len() > 2048 {
                return None;
            }
            let calls = &graph.functions[id as usize].calls;
            budget.spend(calls.len() + local.len())?;
            samples.extend(local.iter().map(|(k, v)| (*k, *v)));
            for e in calls {
                if id == f.fn_id && !(start..=end).contains(&e.index) {
                    continue;
                }
                if let Some(target) = e.prediction {
                    children.push(target.id());
                }
            }
        }
        let representations = samples
            .values()
            .filter(|v| matches!(v, Hint::View(_) | Hint::Array | Hint::Record))
            .count();
        if accesses == 0 || representations == 0 {
            return None;
        }
        let cost = (accesses + 1) * (representations.min(8) * 3 + 1);
        Some((cost as u128, samples))
    }
}
