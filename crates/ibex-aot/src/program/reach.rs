//! @ref LLP 0037.000#3 — link origins across arguments, captures and returns.
//!
//! This is a prediction pass, not a points-to proof. We see neither every
//! caller nor every write. All consumers must resolve the current callee,
//! receiver and captures, even at sites with one candidate.

use super::flow::{Flow, Origin, Value};
use super::{CallSite, Prediction, Program};
use crate::analyze::{DecodedOp as Op, FuncAnalysis, Inst};
use ibex_bc::ModuleView;
use std::collections::{HashMap, VecDeque};

#[cfg(feature = "linked-regions")]
#[path = "kinds.rs"]
pub(crate) mod kinds;

impl Program {
    /// Fill gaps in the ordinary call graph. Leave counts and conservative
    /// effect summaries untouched, including unknown effects on opaque calls.
    pub fn link(
        view: &ModuleView<'_>,
        feedback: Option<&crate::PgoFeedback>,
    ) -> Result<Self, String> {
        let mut program = Self::analyze(view, feedback)?;
        if let Some((solver, sites)) = solve_program(view, &program, |_, _| Some(())) {
            program.apply_origins(&solver, sites);
        }
        Ok(program)
    }

    fn apply_origins(&mut self, solver: &Graph, sites: Sites) {
        for Candidate {
            caller,
            edge,
            targets,
        } in candidates(solver, sites)
        {
            let summary = &mut self.functions[caller];
            let at = &mut summary.calls[edge];
            if at.prediction.is_none() {
                if let [id] = *targets {
                    at.prediction = Some(Prediction::Origin(id));
                } else {
                    let pc = self.bodies[caller].insts[at.index].pc;
                    summary.alternatives.insert(pc, targets);
                }
            }
        }
    }
}

type Id = usize;

// Graph construction and execution have separate limits. An exhausted
// worklist budget discards the whole trial, including early singletons.
const LIMIT: usize = 1 << 20;
const WIDTH: usize = 4;

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Source {
    Closure(u32),
    Allocation(Id),
    Prototype(u32),
    Instance(u32),
    Global,
    Wide,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Key {
    Capture(u8),
    Cell,
    Member(u32),
    Element,
    Index(u16),
    Computed,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Name {
    Local(u32, bool, usize, u8),
    This(u32),
    Return(u32),
    Field(Source, Key),
}

fn local(f: u32, v: Value) -> Name {
    let (inst, pc) = match v.origin {
        Origin::Operation(pc) => (true, pc),
        Origin::Parameter(pc) => (false, pc),
    };
    Name::Local(f, inst, pc, v.register)
}

#[derive(Clone, Copy)]
enum Use {
    Copy(Id),
    Read(Key, Id),
    Write(Key, Id),
    Invoke(usize),
    Owner(Source),
    Inherited(Key, Id),
}

struct Call {
    receiver: Option<Id>,
    args: Vec<Id>,
    result: Id,
    construct: bool,
}

#[derive(Default)]
struct Node {
    sources: Vec<Source>,
    users: Vec<Use>,
}

struct Graph {
    names: HashMap<Name, Id>,
    nodes: Vec<Node>,
    calls: Vec<Call>,
    work: VecDeque<(Source, Use)>,
    users: usize,
    remaining: usize,
    prototype: Option<u32>,
}

impl Graph {
    fn new(view: &ModuleView<'_>) -> Self {
        Self {
            names: HashMap::new(),
            nodes: vec![],
            calls: vec![],
            work: VecDeque::new(),
            users: 0,
            remaining: LIMIT * 4,
            prototype: (0..view.header.num_strings)
                .find(|&i| crate::closed_world::name(view, i) == Some(b"prototype")),
        }
    }

    fn fresh(&mut self) -> Id {
        let id = self.nodes.len();
        self.nodes.push(Node::default());
        id
    }

    fn id(&mut self, name: Name) -> Id {
        if let Some(&id) = self.names.get(&name) {
            return id;
        }
        let id = self.fresh();
        self.names.insert(name, id);
        id
    }

    fn insert(&mut self, id: Id, mut source: Source) {
        let node = &mut self.nodes[id];
        if node.sources.contains(&source) || node.sources.contains(&Source::Wide) {
            return;
        }
        if source == Source::Wide || node.sources.len() == WIDTH {
            node.sources.clear();
            source = Source::Wide;
        }
        node.sources.push(source);
        self.work.extend(node.users.iter().map(|&u| (source, u)));
    }

    fn watch(&mut self, id: Id, user: Use) {
        let node = &mut self.nodes[id];
        self.users += 1;
        node.users.push(user);
        self.work.extend(node.sources.iter().map(|&s| (s, user)));
    }

    fn copy(&mut self, src: Id, dst: Id) {
        if src != dst {
            self.watch(src, Use::Copy(dst));
        }
    }

    fn invoke(&mut self, source: Source, call: usize) {
        let result = self.calls[call].result;
        let Source::Closure(id) = source else {
            if source == Source::Wide {
                self.insert(result, source);
            }
            return;
        };
        let ret = self.id(Name::Return(id));
        self.copy(ret, result);
        if self.calls[call].construct {
            self.insert(result, Source::Instance(id));
        }
        if let Some(receiver) = self.calls[call].receiver {
            let this = self.id(Name::This(id));
            self.copy(receiver, this);
        }
        for index in 0..self.calls[call].args.len() {
            let arg = self.calls[call].args[index];
            let formal = self.id(Name::Local(id, false, 0, index as u8));
            self.copy(arg, formal);
        }
    }

    fn solve(&mut self) -> Option<()> {
        while let Some((source, user)) = self.work.pop_front() {
            if self.exhausted() {
                return None;
            }
            self.remaining -= 1;
            match user {
                Use::Copy(dst) => self.insert(dst, source),
                Use::Invoke(index) => self.invoke(source, index),
                Use::Write(key, src) if source != Source::Wide => {
                    let field = self.id(Name::Field(source, key));
                    self.copy(src, field);
                    if matches!(key, Key::Member(_)) {
                        self.watch(src, Use::Owner(source));
                    }
                }
                Use::Write(..) => {}
                Use::Owner(parent) => {
                    // A function installed on a record may be entered as one
                    // of its methods. This seeds calls on this even without a
                    // visible caller. Passing the method around is still legal.
                    if let Source::Closure(f) = source {
                        let this = self.id(Name::This(f));
                        self.insert(this, parent);
                    }
                }
                Use::Inherited(_, dst) if source == Source::Wide => self.insert(dst, source),
                Use::Inherited(key, dst) => {
                    // Bound the prototype search to the immediate owner.
                    let field = self.id(Name::Field(source, key));
                    self.copy(field, dst);
                    let unknown = self.id(Name::Field(source, Key::Computed));
                    self.copy(unknown, dst);
                }
                Use::Read(_, dst) if source == Source::Wide => self.insert(dst, source),
                Use::Read(key, dst) => {
                    let field = self.id(Name::Field(source, key));
                    self.copy(field, dst);
                    if matches!(key, Key::Member(_) | Key::Index(_)) {
                        let unknown = self.id(Name::Field(source, Key::Computed));
                        self.copy(unknown, dst);
                    }
                    if let Key::Member(atom) = key {
                        match source {
                            Source::Closure(f) if Some(atom) == self.prototype => {
                                self.insert(dst, Source::Prototype(f));
                            }
                            Source::Instance(f) => {
                                if let Some(name) = self.prototype {
                                    let proto =
                                        self.id(Name::Field(Source::Closure(f), Key::Member(name)));
                                    self.watch(proto, Use::Inherited(key, dst));
                                }
                                let owner = Source::Prototype(f);
                                let inherited = self.id(Name::Field(owner, key));
                                self.copy(inherited, dst);
                                let unknown = self.id(Name::Field(owner, Key::Computed));
                                self.copy(unknown, dst);
                            }
                            _ => {}
                        }
                    }
                }
            }
        }
        (!self.exhausted()).then_some(())
    }

    fn exhausted(&self) -> bool {
        self.remaining == 0
            || self.users >= LIMIT
            || self.nodes.len() >= LIMIT
            || self.work.len() >= LIMIT
    }

    fn call(&mut self, target: Id, info: Call) {
        let index = self.calls.len();
        self.calls.push(info);
        self.watch(target, Use::Invoke(index));
    }

    fn scan(
        &mut self,
        view: &ModuleView<'_>,
        flow: &Flow<'_>,
        sites: &mut Vec<(usize, usize, Id)>,
    ) -> Option<()> {
        let body = flow.body();
        let f = body.fn_id;
        for block in flow.blocks() {
            if self.exhausted() {
                return None;
            }
            for edge in &block.successors {
                for &(reg, value) in &edge.arguments {
                    let from = self.id(local(f, value));
                    let to = self.id(Name::Local(f, false, edge.target, reg));
                    self.copy(from, to);
                }
            }
        }
        let mut templates = HashMap::new();
        let mut lengths = [None; 256];
        let mut counted_exit = None;
        let mut ordinal = 0;
        for (i, inst) in body.insts.iter().enumerate() {
            if self.exhausted() {
                return None;
            }
            let step = flow.step(i);
            for &(r, _) in &step.definitions {
                lengths[r as usize] = None;
            }
            if let Op::NewArray { dst, .. } = inst.op {
                lengths[dst as usize] = Some(0u16);
            }
            if inst.op.jump_target().is_some() && counted_exit != Some(i) {
                lengths.fill(None);
            }
            let at = Operands { body, step, inst };
            match inst.op {
                Op::ArrayPush { arr, val } => {
                    // ArrayPush during construction often builds a table of
                    // export cells. A general index only gets the union.
                    if let Some(n) = lengths[arr as usize] {
                        if let Some(stop) = fresh_run(body, i, val, n) {
                            let table = at.input(self, arr)?;
                            for slot in n..stop {
                                let item = self.fresh();
                                self.insert(item, Source::Allocation(item));
                                self.watch(table, Use::Write(Key::Index(slot), item));
                            }
                            counted_exit = Some(i + 1);
                            lengths[arr as usize] = Some(stop);
                        } else {
                            at.store(self, arr, Key::Index(n), val)?;
                            lengths[arr as usize] = n.checked_add(1);
                        }
                    }
                    at.store(self, arr, Key::Element, val)?;
                }
                Op::PutOwnBySlot { obj, slot, val } => {
                    if let Some(Op::NewObjectWithBuffer { tid, .. }) = at.definition(obj) {
                        let names = templates
                            .entry(tid)
                            .or_insert_with(|| view.obj_template(tid));
                        if let Some(&(atom, _)) = names.as_ref()?.get(slot as usize) {
                            at.store(self, obj, Key::Member(atom), val)?;
                        }
                    }
                }

                Op::GetByVal { .. } | Op::PutByVal { .. } | Op::DefineOwn { .. } => {
                    self.computed(at)?
                }
                _ => {
                    if let Some(site) = CallSite::at(inst) {
                        let target = self.call_site(at, &site)?;
                        sites.push((f as usize, ordinal, target));
                        ordinal += 1;
                    } else {
                        self.definition(at)?;
                    }
                }
            }
        }
        Some(())
    }

    fn definition(&mut self, at: Operands<'_>) -> Option<()> {
        let f = at.body.fn_id;
        match at.op() {
            Op::NewClosure { dst, fn_id, .. } | Op::NewClosure1 { dst, fn_id, .. } => {
                let id = at.output(self, dst)?;
                let fun = Source::Closure(fn_id.into());
                self.insert(id, fun);
                if let Op::NewClosure1 { uv, .. } = at.op() {
                    let src = at.input(self, uv)?;
                    let cap = self.id(Name::Field(fun, Key::Capture(0)));
                    self.copy(src, cap);
                }
            }
            Op::NewObject { dst, .. }
            | Op::NewArray { dst, .. }
            | Op::NewObjectWithBuffer { dst, .. }
            | Op::NewArrayWithBuffer { dst, .. }
            | Op::NewObjectWithProto { dst, .. }
            | Op::NewCell { dst, .. } => {
                let id = at.output(self, dst)?;
                self.insert(id, Source::Allocation(id));
                if let Op::NewCell { src, .. } = at.op() {
                    let val = at.input(self, src)?;
                    let cell = self.id(Name::Field(Source::Allocation(id), Key::Cell));
                    self.copy(val, cell);
                }
            }
            Op::SetClosureUpval { cl, idx, val } => at.store(self, cl, Key::Capture(idx), val)?,
            Op::GetUpval { .. } | Op::GetUpvals { .. } => {
                let (dst, start, count) = match at.op() {
                    Op::GetUpval { dst, idx } => (dst, idx, 1),
                    Op::GetUpvals { dst, start, count } => (dst, start, count),
                    _ => unreachable!(),
                };
                for j in 0..count {
                    let from = self.id(Name::Field(
                        Source::Closure(f),
                        Key::Capture(start.checked_add(j)?),
                    ));
                    let to = at.output(self, dst.checked_add(j)?)?;
                    self.copy(from, to);
                }
            }
            Op::LoadCell { dst, cell } => at.load(self, cell, Key::Cell, dst)?,
            Op::StoreCell { cell, val } => at.store(self, cell, Key::Cell, val)?,
            Op::LoadGlobal(dst) => {
                let to = at.output(self, dst)?;
                self.insert(to, Source::Global);
            }
            Op::LoadThis(dst) => {
                let from = self.id(Name::This(f));
                let to = at.output(self, dst)?;
                self.copy(from, to);
            }
            Op::GetGlobalById { dst, atom, .. } => {
                let from = self.id(Name::Field(Source::Global, Key::Member(atom.into())));
                let to = at.output(self, dst)?;
                self.copy(from, to);
            }
            Op::PutGlobalById { atom, val, .. } => {
                let from = at.input(self, val)?;
                let to = self.id(Name::Field(Source::Global, Key::Member(atom.into())));
                self.copy(from, to);
            }
            Op::GetById { dst, obj, atom, .. } => {
                at.load(self, obj, Key::Member(atom.into()), dst)?
            }
            Op::PutById { obj, atom, val, .. } => {
                at.store(self, obj, Key::Member(atom.into()), val)?
            }
            Op::GetByIdx { dst, obj, idx } => at.load(self, obj, Key::Index(idx), dst)?,
            Op::PutByIdx { obj, val, idx } => {
                at.store(self, obj, Key::Index(idx), val)?;
                at.store(self, obj, Key::Element, val)?;
            }

            Op::Ret(r) => {
                let from = at.input(self, r)?;
                let to = self.id(Name::Return(at.body.fn_id));
                self.copy(from, to);
            }
            Op::Construct { dst, base, argc } => {
                let target = at.input(self, base)?;
                let result = at.output(self, dst)?;
                let args = (0..argc)
                    .map(|k| at.input(self, base.checked_add(2)?.checked_add(k)?))
                    .collect::<Option<_>>()?;
                self.call(
                    target,
                    Call {
                        receiver: Some(result),
                        args,
                        result,
                        construct: true,
                    },
                );
            }
            _ => {}
        }
        Some(())
    }

    fn computed(&mut self, at: Operands<'_>) -> Option<()> {
        match at.op() {
            Op::GetByVal { dst, obj, key } => {
                let field = match at.definition(key) {
                    Some(Op::LoadStr { sid, .. }) => Key::Member(sid),
                    _ => Key::Element,
                };
                at.load(self, obj, field, dst)?;
            }
            Op::DefineOwn {
                obj,
                key,
                val,
                flags,
            } if flags & ibex_bc::spec::DEFINE_KIND_MASK != ibex_bc::spec::DEFINE_KIND_VALUE => {
                let owner = at.input(self, obj)?;
                let accessor = at.input(self, val)?;
                let wide = self.fresh();
                self.insert(wide, Source::Wide);
                let name = match at.definition(key) {
                    Some(Op::LoadStr { sid, .. }) => Key::Member(sid),
                    _ => Key::Computed,
                };
                self.watch(owner, Use::Write(name, wide));
                let target = self.fresh();
                self.call(
                    accessor,
                    Call {
                        receiver: Some(owner),
                        args: Vec::new(),
                        result: target,
                        construct: false,
                    },
                );
            }
            Op::PutByVal { obj, key, val } | Op::DefineOwn { obj, key, val, .. } => {
                if let Some(Op::LoadStr { sid, .. }) = at.definition(key) {
                    at.store(self, obj, Key::Member(sid), val)?;
                } else {
                    at.store(self, obj, Key::Element, val)?;
                    let wide = self.fresh();
                    self.insert(wide, Source::Wide);
                    let id = at.input(self, obj)?;
                    self.watch(id, Use::Write(Key::Computed, wide));
                }
            }

            _ => return None,
        }
        Some(())
    }

    fn call_site(&mut self, at: Operands<'_>, site: &CallSite) -> Option<Id> {
        let receiver = match site.receiver {
            Some(r) => Some(at.input(self, r)?),
            None => None,
        };
        let target = if let Some(reg) = site.target {
            at.input(self, reg)?
        } else {
            let target = self.fresh();
            let atom = site.lookup?.0;
            self.watch(receiver?, Use::Read(Key::Member(atom.into()), target));
            target
        };
        let args = site
            .args
            .iter()
            .map(|&r| at.input(self, r))
            .collect::<Option<_>>()?;
        let result = at.output(self, site.dst)?;
        self.call(
            target,
            Call {
                receiver,
                args,
                result,
                construct: false,
            },
        );
        Some(target)
    }
}

#[derive(Clone, Copy)]
struct Operands<'a> {
    body: &'a FuncAnalysis,
    step: &'a super::flow::Step,
    inst: &'a Inst,
}
impl Operands<'_> {
    fn op(self) -> Op {
        self.inst.op
    }
    fn input(self, g: &mut Graph, r: u8) -> Option<Id> {
        Some(g.id(local(self.body.fn_id, self.step.input(r)?)))
    }
    fn output(self, g: &mut Graph, r: u8) -> Option<Id> {
        Some(g.id(local(self.body.fn_id, self.step.output(r)?)))
    }
    fn definition(self, r: u8) -> Option<Op> {
        let Origin::Operation(pc) = self.step.input(r)?.origin else {
            return None;
        };
        Some(self.body.insts[*self.body.pc_to_idx.get(&pc)?].op)
    }
    fn load(self, g: &mut Graph, reg: u8, key: Key, dst: u8) -> Option<()> {
        let obj = self.input(g, reg)?;
        let to = self.output(g, dst)?;
        g.watch(obj, Use::Read(key, to));
        Some(())
    }
    fn store(self, g: &mut Graph, reg: u8, key: Key, val: u8) -> Option<()> {
        let obj = self.input(g, reg)?;
        let src = self.input(g, val)?;
        g.watch(obj, Use::Write(key, src));
        Some(())
    }
}

struct Candidate {
    caller: usize,
    edge: usize,
    targets: Box<[u32]>,
}

type Sites = Vec<(usize, usize, Id)>;

fn solve_program(
    view: &ModuleView<'_>,
    program: &Program,
    mut observe: impl FnMut(&mut Graph, &Flow<'_>) -> Option<()>,
) -> Option<(Graph, Sites)> {
    let mut solver = Graph::new(view);
    let mut sites = vec![];
    // Bound the temporary SSA live sets before allocating them. Each
    // instruction also consumes work even when it has no useful output.
    let mut live_remaining = LIMIT * 8;
    for f in &program.bodies {
        solver.remaining = solver.remaining.checked_sub(f.insts.len())?;
        let live = f.live_in.iter().map(|s| s.len()).sum::<usize>();
        live_remaining = live_remaining.checked_sub(live)?;
        if f.insts.len() > LIMIT / 4 || live > LIMIT * 2 {
            return None;
        }
        let flow = Flow::new(program, f.fn_id)?;
        solver.scan(view, &flow, &mut sites)?;
        observe(&mut solver, &flow)?;
    }
    solver.solve()?;
    Some((solver, sites))
}

fn candidates(solver: &Graph, sites: Sites) -> Vec<Candidate> {
    sites
        .into_iter()
        .filter_map(|(caller, edge, id)| {
            let sources = &solver.nodes[id].sources;
            if sources.is_empty() {
                return None;
            }
            let mut targets = Vec::with_capacity(sources.len());
            for &source in sources {
                let Source::Closure(f) = source else {
                    return None;
                };
                targets.push(f);
            }
            targets.sort_unstable();
            Some(Candidate {
                caller,
                edge,
                targets: targets.into_boxed_slice(),
            })
        })
        .collect()
}

// @ref LLP 0037.000#3 — estimate array positions during initialization.
// An induction variable that advances once per fresh record separates
// the allocations at one site. These are positions in an offline graph,
// never addresses embedded in the generated program.
fn fresh_run(body: &crate::analyze::FuncAnalysis, i: usize, value: u8, next: u16) -> Option<u16> {
    let first = i.checked_sub(3)?;
    let init = &body.insts[first..=i];
    let Op::IncAndJLessN { ra, rb, target } = body.insts.get(i + 1)?.op else {
        return None;
    };
    if target != init[2].pc
        || ra == rb
        || ra == value
        || rb == value
        || !matches!(init[2].op,Op::NewArrayWithBuffer{dst,..} | Op::NewObjectWithBuffer{dst,..} if dst==value)
    {
        return None;
    }
    fn literal(op: Op, r: u8) -> Option<u16> {
        match op {
            Op::LoadZero(dst) if dst == r => Some(0),
            Op::LoadI8 { dst, imm } if dst == r => u16::try_from(imm).ok(),
            Op::LoadI32 { dst, imm } if dst == r => u16::try_from(imm).ok(),
            _ => None,
        }
    }
    let start = literal(init[0].op, ra)?;
    let stop = literal(init[1].op, rb)?;
    (start == next && stop > start && stop - start <= 4096).then_some(stop)
}

pub(crate) type Targets = std::collections::BTreeMap<(u32, usize), u32>;

#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Reach {
    Off,
    Calls,
    Traversals,
    Loops,
}

impl Reach {
    pub(crate) fn selected() -> Self {
        match std::env::var("IBEX_AOT_IBEX4_REACH").as_deref() {
            Ok("calls") => Self::Calls,
            Ok("traversals") => Self::Traversals,
            Ok("loops") => Self::Loops,
            _ => Self::Off,
        }
    }

    pub(crate) fn traversals(self) -> bool {
        matches!(self, Self::Traversals | Self::Loops)
    }

    pub(crate) fn direct_targets(
        self,
        view: &ModuleView<'_>,
        plan: Option<&Program>,
    ) -> Result<Targets, String> {
        let mut result = Targets::new();
        let owned;
        let graph = match (self, plan) {
            (Self::Off, _) => return Ok(result),
            (Self::Traversals | Self::Loops, Some(graph)) => graph,
            _ => {
                owned = Program::link(view, None)?;
                &owned
            }
        };
        for (body, summary) in graph.bodies.iter().zip(&graph.functions) {
            for e in &summary.calls {
                if let Some(Prediction::Origin(id)) = e.prediction {
                    result.insert((body.fn_id, body.insts[e.index].pc), id);
                }
            }
        }
        Ok(result)
    }
}

// @ref LLP 0037.000#232 — a closed traversal may consume a callback
// parameter with several origins. Every arm needs its own live guard,
// binding slots and exit. No branch reaches an unchecked final arm.
#[derive(Clone, Copy)]
pub(crate) enum Predictions<'a> {
    Observed(&'a crate::PgoFeedback),
    Static(&'a crate::program::Program),
}

impl Predictions<'_> {
    /// Only one proposal is useful where there is room for one checked arm.
    pub(crate) fn single(self, f: &FuncAnalysis, inst: &Inst) -> Option<u32> {
        match self.targets(f, inst).as_slice() {
            [id] => Some(*id),
            _ => None,
        }
    }

    pub(crate) fn targets(self, f: &FuncAnalysis, inst: &Inst) -> Vec<u32> {
        match self {
            Self::Observed(p) => p
                .mono_callee(f.fn_id, inst.pc, inst.len)
                .into_iter()
                .collect(),
            Self::Static(graph) => {
                let summary = &graph.functions[f.fn_id as usize];
                if let Some(ids) = summary.alternatives.get(&inst.pc) {
                    return ids.to_vec();
                }
                summary
                    .calls
                    .iter()
                    .find(|edge| graph.bodies[f.fn_id as usize].insts[edge.index].pc == inst.pc)
                    .and_then(|e| e.prediction)
                    .map(|p| p.id())
                    .into_iter()
                    .collect()
            }
        }
    }
}
