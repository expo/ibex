//! Loops whose registers live in C locals as integers or doubles.
//!
//! A second copy of a loop nest keeps every number as an `int64_t` with a known range or as a
//! `double`, and every array as base, length and kind. Nothing in it can move an object, so these
//! facts hold until the copy ends. A value that does not fit its form leaves for the ordinary copy at
//! the same instruction, with the same registers: nothing is undone or repeated.
//!
//! @ref LLP 0024#19-loops-on-unboxed-registers-2026-12-19 — forms, guesses and exits

use crate::analyze::{DecodedOp::*, FuncAnalysis, Inst, RegSet, op_normal_succs, op_use_def};
use crate::emit::EmitCtx;
use crate::forms_demand::{self as demand, Demand};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write;

#[path = "forms_call.rs"]
mod call;
pub(crate) use call::{Leaves, leaves};

/// Every integer of a form is exact as a double.
const EXACT: i64 = 1 << 53;
/// A result that has to stay an integer is tested against this bound, so later sums need no test.
const WIDE: i64 = 1 << 48;
const INT32: Form = Form::Int(i32::MIN as i64, i32::MAX as i64);

#[derive(Clone, Copy, PartialEq, Debug)]
enum Form {
    /// Not live, or not the same kind of value on every path.
    Dead,
    /// `_i{r}`, never -0 unless no later use can tell.
    Int(i64, i64),
    /// `_d{r}`
    Dbl,
    /// `_i{r}`, 0 or 1
    Bool,
    /// `r{r}`, as in ordinary code
    Box,
}

#[derive(Clone, Copy, PartialEq, Debug)]
struct Cmp {
    result: u32,
    op: &'static str,
    sides: [(u32, i64, i64); 2],
}

#[derive(Clone, PartialEq, Debug)]
struct State {
    forms: Vec<Form>,
    /// Registers with the same number hold the same value.
    values: Vec<u32>,
    /// Values whose array is open in `_a{register}`, and whether it may be written.
    arrays: BTreeMap<u32, (u8, bool)>,
    cmp: Option<Cmp>,
    /// A store or a backedge came before, so the code cannot start again.
    started: bool,
}

/// What surrounds the typed code.
enum Around<'a> {
    /// A loop nest of ordinary code.
    Loop(&'a EmitCtx<'a>),
    /// Nothing: the code is a whole function, called from a nest.
    Function(&'a ibex_bc::ModuleView<'a>),
}

pub(crate) struct Forms<'a> {
    around: Around<'a>,
    fa: &'a FuncAnalysis,
    top: usize,
    end: usize,
    /// Where the code before the nest goes in. A `while` loop starts at its test, at the bottom.
    entry: usize,
    demand: &'a Demand,
    headers: BTreeSet<usize>,
    /// Backward jumps. Both copies of a loop can go on after one.
    back_jumps: BTreeSet<usize>,
    states: BTreeMap<usize, (State, u32)>,
    changed: bool,
    cells: BTreeMap<u8, Form>,
    /// Registers with element accesses.
    arrays: RegSet,
    invariant_arrays: RegSet,
    written: RegSet,
    opened: RegSet,
    /// Array locals used by a load, including loads through a copied register.
    loaded: RegSet,
    /// The state at the start of the current instruction, where a failed guess leaves.
    before: State,
    exits: BTreeMap<usize, State>,
    misses: BTreeSet<usize>,
    emit: bool,
    loops: bool,
    ret: Option<Form>,
    /// Innermost loops with a second copy for arrays of doubles: the end and the arrays.
    twins: BTreeMap<usize, (usize, Vec<u8>)>,
    /// The loop whose second copy is being emitted.
    twin: Option<usize>,
}

pub(crate) struct Nest {
    pub entry: usize,
    pub code: String,
    pub misses: BTreeSet<usize>,
}

impl Nest {
    /// The typed copy, at the head of the ordinary one.
    pub(crate) fn emit(&self, out: &mut String, ctx: &EmitCtx<'_>) {
        let entry = self.entry;
        let _ = writeln!(out, "    if (__builtin_expect(_tries_f{entry} != 0u && budget != 0u, 0)) {{ unsigned _before = budget;");
        let _ = writeln!(out, "        --_tries_f{entry};");
        reset_caches(out, ctx);
        out.push_str(&self.code);
        out.push_str("    }\n");
    }
}

/// An exit into the middle of ordinary code skips the code that fills or resets its caches.
pub(crate) fn reset_caches(out: &mut String, ctx: &EmitCtx<'_>) {
    for slot in 0..ctx.cse.num_slots {
        let _ = writeln!(out, "        _cse_hdr_{slot} = 0u;");
    }
    for id in 0..ctx.glicm_plan.loops.len() {
        let _ = writeln!(out, "        _glicm_ok_{id} = 0u;");
    }
    for id in 0..ctx.ta_plan.loops.len() {
        let _ = writeln!(out, "        _tah_ok_{id} = 0u;");
    }
    for id in 0..ctx.dv_plan.loops.len() {
        let _ = writeln!(out, "        _dvh_ok_{id} = 0u; _dvh_ret_{id} = 4u;");
    }
}

/// The outermost loops that the typed copy can run, with their code.
pub(crate) fn plan(ctx: &EmitCtx<'_>) -> Vec<Nest> {
    let fa = ctx.fa;
    let mut nests = Vec::new();
    if !fa.has_loops || !fa.handlers.is_empty() || fa.meta.num_regs > 64 {
        return nests;
    }
    let mut ends = BTreeMap::new();
    for (i, inst) in fa.insts.iter().enumerate() {
        if let Some(target) = inst.op.jump_target().filter(|&t| t <= inst.pc) {
            ends.insert(fa.pc_to_idx[&target], i);
        }
    }
    let affine = crate::loop_opt::affine::plan_affine_loops(fa);
    let demand = demand::analyze(fa);
    let mut done = 0;
    for (&top, &end) in &ends {
        if top < done || end - top > 400 {
            continue;
        }
        // Clang vectorizes these loops, or they run several rows at a time.
        let mut grid = String::new();
        ends.range(top..=end).for_each(|(&i, _)| crate::loop_opt_grid::emit(&mut grid, fa, i));
        if !grid.is_empty()
            || fa.insts[top..=end].iter().any(|inst| fa.counted_loops.contains_key(&inst.pc))
            || affine.range(top..=end).next().is_some()
        {
            continue;
        }
        let typed_call = |inst: &Inst| ctx.hints.leaves.calls.contains_key(&(fa.fn_id, inst.pc));
        if !worth_it(&fa.insts[top..=end], typed_call) {
            continue;
        }
        if let Some(nest) = Forms::new(Around::Loop(ctx), fa, &demand, top, end).and_then(Forms::build) {
            done = end;
            nests.push(nest);
        }
    }
    nests
}

impl State {
    fn set(&mut self, reg: u8, form: Form, value: u32) {
        self.forms[reg as usize] = form;
        self.values[reg as usize] = value;
    }
    fn form(&self, reg: u8) -> Form {
        self.forms[reg as usize]
    }
    fn value(&self, reg: u8) -> u32 {
        self.values[reg as usize]
    }
    /// The value is now known to lie in `lo..=hi`.
    fn narrow(&mut self, value: u32, lo: i64, hi: i64) {
        for (form, &v) in self.forms.iter_mut().zip(&self.values) {
            if let Form::Int(a, b) = form
                && v == value
                && lo.max(*a) <= hi.min(*b)
            {
                *form = Form::Int(lo.max(*a), hi.min(*b));
            }
        }
    }
}

fn range(lo: i128, hi: i128) -> Option<Form> {
    let limit = i128::from(EXACT);
    (lo >= -limit && hi <= limit).then_some(Form::Int(lo as i64, hi as i64))
}

fn products(a: (i64, i64), b: (i64, i64)) -> (i128, i128) {
    let all = [(a.0, b.0), (a.0, b.1), (a.1, b.0), (a.1, b.1)].map(|(x, y)| i128::from(x) * i128::from(y));
    (*all.iter().min().unwrap(), *all.iter().max().unwrap())
}

impl<'a> Forms<'a> {
    fn new(around: Around<'a>, fa: &'a FuncAnalysis, demand: &'a Demand, top: usize, end: usize) -> Option<Self> {
        let n = fa.insts.len();
        let inside = |i: usize| (top..=end).contains(&i);
        let mut entry = None;
        let mut headers = BTreeSet::new();
        let mut back_jumps = BTreeSet::new();
        let mut written = RegSet::EMPTY;
        let mut defs = RegSet::EMPTY;
        let mut arrays = RegSet::EMPTY;
        for (i, inst) in fa.insts.iter().enumerate() {
            if !inside(i) {
                for s in op_normal_succs(inst.op, i, n, &fa.pc_to_idx).into_iter().flatten().filter(|&s| inside(s)) {
                    if entry.is_some_and(|e| e != s) {
                        return None;
                    }
                    entry = Some(s);
                }
                continue;
            }
            defs.union_with(op_use_def(inst.op, fa.meta.num_regs).1);
            if let Some(target) = inst.op.jump_target().filter(|&t| t <= inst.pc) {
                headers.insert(fa.pc_to_idx[&target]);
                back_jumps.insert(i);
            }
            match inst.op {
                GetByVal { obj, .. } | GetLength { obj, .. } => arrays.insert(obj),
                PutByVal { obj, .. } => {
                    arrays.insert(obj);
                    written.insert(obj);
                }
                _ => {}
            }
        }
        let mut cells: BTreeMap<u8, u16> = BTreeMap::new();
        for (i, inst) in fa.insts.iter().enumerate().take(end + 1).skip(top) {
            if let LoadCell { dst, cell } = inst.op
                && !defs.contains(cell)
            {
                *cells.entry(cell).or_default() |= demand.after(i, dst);
            }
        }
        let entry = entry.unwrap_or(top);
        let before = State {
            forms: vec![Form::Dead; fa.meta.num_regs.into()],
            values: vec![0; fa.meta.num_regs.into()],
            arrays: BTreeMap::new(),
            cmp: None,
            started: false,
        };
        Some(Self {
            around,
            fa,
            top,
            end,
            entry,
            demand,
            headers,
            back_jumps,
            states: BTreeMap::new(),
            changed: false,
            cells: cells.into_iter().map(|(r, d)| (r, guess(d, true))).collect(),
            arrays,
            invariant_arrays: arrays.difference(defs).intersect(fa.live_in[entry]),
            written,
            opened: RegSet::EMPTY,
            loaded: RegSet::EMPTY,
            before,
            exits: BTreeMap::new(),
            misses: BTreeSet::new(),
            emit: false,
            loops: false,
            ret: None,
            twins: BTreeMap::new(),
            twin: None,
        })
    }

    fn build(mut self) -> Option<Nest> {
        self.settle()?;
        if !self.loops {
            return None;
        }
        let body = self.body();
        let code = self.frame(&body);
        Some(Nest { entry: self.entry, code, misses: self.misses })
    }

    /// Walk until the forms at every label are stable.
    fn settle(&mut self) -> Option<()> {
        let mut entry = self.before.clone();
        for r in self.fa.live_in[self.entry].iter() {
            let form = if self.invariant_arrays.contains(r) || self.cells.contains_key(&r) {
                Form::Box
            } else {
                guess(self.demand.before(self.entry, r), true)
            };
            entry.set(r, form, u32::from(r) + 1);
        }
        for r in self.invariant_arrays.iter() {
            entry.arrays.insert(u32::from(r) + 1, (r, self.written.contains(r)));
            self.opened.insert(r);
        }
        self.states.insert(self.entry, (entry, 0));
        for round in 0.. {
            self.changed = false;
            self.walk(&mut String::new(), self.top, self.end);
            if !self.changed {
                return Some(());
            }
            if round == 60 {
                return None;
            }
        }
        None
    }

    /// The code at stable forms.
    fn body(&mut self) -> String {
        self.emit = true;
        self.find_twins();
        let mut out = String::new();
        self.walk(&mut out, self.top, self.end);
        for (top, (end, _)) in self.twins.clone() {
            self.twin = Some(top);
            out.push_str("    {\n");
            self.walk(&mut out, top, end);
            out.push_str("    }\n");
        }
        out
    }

    /// Find innermost loops that are worth a copy without tests of the element kind.
    fn find_twins(&mut self) {
        let mut ends = BTreeMap::new();
        for (i, inst) in self.fa.insts.iter().enumerate().take(self.end + 1).skip(self.top) {
            if let Some(target) = inst.op.jump_target().filter(|&t| t <= inst.pc) {
                ends.insert(self.fa.pc_to_idx[&target], i);
            }
        }
        for (&top, &end) in &ends {
            let Some((st, _)) = self.states.get(&top).filter(|_| end - top <= 120 && !ends.range(top..=end).any(|(&t, _)| t != top)) else {
                continue;
            };
            let used = self.fa.insts[top..=end].iter().filter_map(|inst| match inst.op {
                GetByVal { obj, .. } | PutByVal { obj, .. } => st.arrays.get(&st.value(obj)).map(|a| a.0),
                _ => None,
            });
            let used: BTreeSet<u8> = used.collect();
            // The kinds are tested where the copy is entered. A register that the loop assigns can
            // open another array in the same local on the way round.
            let mut defs = RegSet::EMPTY;
            self.fa.insts[top..=end].iter().for_each(|inst| defs.union_with(op_use_def(inst.op, self.fa.meta.num_regs).1));
            // The local must also hold its own register's array at the head, not that of an alias.
            let own = |a: u8| !defs.contains(a) && holds_own(st, a);
            if !used.is_empty() && used.iter().all(|&a| own(a)) {
                self.twins.insert(top, (end, used.into_iter().collect()));
            }
        }
    }

    /// Jump to the copy of `target` that fits where the jump comes from.
    fn go(&self, from: Option<usize>, target: usize) -> String {
        let (top, pc) = (self.top, self.fa.insts[target].pc);
        let home = self.twins.iter().find(|&(&h, &(end, _))| (h..=end).contains(&target));
        match home {
            Some((&h, (end, _))) if from.is_some_and(|i| (h..=*end).contains(&i)) => {
                let copy = if self.twin == Some(h) { 'G' } else { 'F' };
                format!("goto {copy}{top}_{pc}; ")
            }
            // The kinds can only be tested where all the arrays are open.
            Some((_, (_, arrays))) if arrays.iter().all(|&a| holds_own(&self.states[&target].0, a)) => {
                format!("if (({}) == 0u) goto G{top}_{pc}; goto F{top}_{pc}; ", kinds(arrays))
            }
            _ => format!("goto F{top}_{pc}; "),
        }
    }

    fn locals(&self, out: &mut String) {
        for r in 0..self.fa.meta.num_regs {
            let _ = writeln!(out, "    int64_t _i{r} = 0; double _d{r} = 0;");
        }
        for r in self.opened.iter() {
            let _ = writeln!(out, "    FmArray _a{r} = {{0}};");
        }
    }

    /// Declarations, tests at the entry, the loop and the ways out.
    fn frame(&mut self, body: &str) -> String {
        let top = self.top;
        self.twin = None;
        let mut out = String::from("    { /* loop on unboxed registers */\n");
        self.locals(&mut out);
        out.push_str("    do {\n");
        let entry = self.states[&self.entry].0.clone();
        for r in self.fa.live_in[self.entry].iter() {
            let _ = match entry.form(r) {
                Form::Int(..) => writeln!(out, "        if (r{r} >= FIRST_TAG_BITS || !fm_exact(u64_to_f64(r{r}), &_i{r})) break;"),
                Form::Dbl => writeln!(out, "        if (r{r} >= FIRST_TAG_BITS) break; _d{r} = u64_to_f64(r{r});"),
                _ => Ok(()),
            };
        }
        for r in self.invariant_arrays.iter() {
            // @ref LLP 0004#indexed-integer-views — leave integer reads to the staged walk.
            let mode = match (self.written.contains(r), self.loaded.contains(r)) {
                (true, false) => "FM_OUTPUT",
                (true, true) => "1",
                (false, _) => "0",
            };
            let _ = writeln!(out, "        if (!FM_OPEN(r{r}, {mode}, _a{r})) break;");
        }
        let mut cells = String::new();
        for (r, form) in &self.cells {
            let _ = writeln!(out, "        uint32_t _s{r} = rd_u32(cage + (uint32_t)r{r} + OFF_UPVAL_VALUE);");
            let _ = match form {
                Form::Int(..) => {
                    let _ = writeln!(cells, "    int64_t _ci{r} = 0;");
                    writeln!(out, "        if (!fm_slot_int(cage, _s{r}, &_ci{r})) break;")
                }
                Form::Dbl => {
                    let _ = writeln!(cells, "    double _cd{r} = 0;");
                    writeln!(out, "        if (!fm_slot_f64(cage, _s{r}, &_cd{r})) break;")
                }
                _ => {
                    let _ = writeln!(cells, "    uint64_t _cr{r} = 0;");
                    writeln!(out, "        _cr{r} = unpack_sv(cage, _s{r});")
                }
            };
        }
        let at = out.find("    do {").unwrap();
        out.insert_str(at, &cells);
        let _ = writeln!(out, "        {}\n    }} while (0);\n    goto Q{top};", self.go(None, self.entry));
        out.push_str(body);
        for (idx, state) in std::mem::take(&mut self.exits) {
            let pc = self.fa.insts[idx].pc;
            let _ = write!(out, "X{top}_{idx}: if (_before - budget > 16u) _tries_f{} = 4u; ", self.entry);
            self.box_all(&mut out, &state, self.fa.live_in[idx]);
            let _ = writeln!(out, "goto ordinary_{pc};");
            self.misses.insert(pc);
        }
        let _ = writeln!(out, "Q{top}: ;\n    }}");
        out
    }

    fn box_all(&self, out: &mut String, st: &State, live: RegSet) {
        for r in live.iter().filter(|&r| !matches!(st.form(r), Form::Dead | Form::Box)) {
            let _ = write!(out, "r{r} = {}; ", boxed(st, r));
        }
    }

    /// Leave for the ordinary copy of the current instruction.
    fn leave(&mut self, idx: usize) -> String {
        if self.emit {
            self.exits.entry(idx).or_insert_with(|| self.before.clone());
        }
        format!("goto X{}_{idx};", self.top)
    }

    fn fail(&mut self, out: &mut String, idx: usize, bad: &str) {
        let leave = self.leave(idx);
        let _ = writeln!(out, "    if (__builtin_expect({bad}, 0)) {leave}");
    }

    fn join(&mut self, idx: usize, st: &State) {
        let live = self.fa.live_in[idx];
        let Some((old, visits)) = self.states.get(&idx) else {
            let mut st = st.clone();
            for r in 0..st.forms.len() as u16 {
                if !live.contains(r as u8) {
                    st.set(r as u8, Form::Dead, 0);
                }
            }
            st.cmp = None;
            self.states.insert(idx, (st, 0));
            self.changed = true;
            return;
        };
        let (mut new, visits) = (old.clone(), *visits);
        let mut pairs: BTreeMap<(u32, u32), u32> = BTreeMap::new();
        for r in live.iter() {
            let i = r as usize;
            new.forms[i] = match (old.forms[i], st.forms[i]) {
                (Form::Int(a, b), Form::Int(c, d)) if (a, b) != (c, d) => {
                    let (mut lo, mut hi) = (a.min(c), b.max(d));
                    if visits > 2 && self.headers.contains(&idx) {
                        let steps = [0, 1 << 31, 1 << 32, WIDE, EXACT];
                        lo = if lo < a { -steps.into_iter().find(|&s| -s <= lo).unwrap_or(EXACT) } else { lo };
                        hi = if hi > b { steps.into_iter().find(|&s| s >= hi).unwrap_or(EXACT) } else { hi };
                    }
                    Form::Int(lo, hi)
                }
                (a, b) => merge(a, b),
            };
            let (a, b) = (old.values[i], st.values[i]);
            new.values[i] = if a == b {
                a
            } else {
                *pairs.entry((a, b)).or_insert(((idx as u32 + 1) << 10 | u32::from(r)) << 1 | 1)
            };
        }
        // An array stays open if both sides opened it in the same local for the same register.
        let mut arrays = BTreeMap::new();
        for r in live.iter() {
            if let (Some(a), Some(b)) = (old.arrays.get(&old.value(r)), st.arrays.get(&st.value(r)))
                && a == b
            {
                arrays.insert(new.value(r), *a);
            }
        }
        new.arrays = arrays;
        new.started |= st.started;
        if new != *old {
            self.changed = true;
            self.states.insert(idx, (new, visits + 1));
        }
    }

    /// Continue at `target`, inside or outside the nest.
    fn edge(&mut self, out: &mut String, idx: usize, st: &State, target: usize) {
        let pc = self.fa.insts[target].pc;
        if !(self.top..=self.end).contains(&target) {
            self.box_all(out, st, self.fa.live_in[target]);
            if self.fa.cfg_label_pcs.contains(&pc) {
                let _ = write!(out, "goto L_pc_{pc}; ");
            } else {
                self.misses.insert(pc);
                let _ = write!(out, "goto ordinary_{pc}; ");
            }
            return;
        }
        let back = target <= idx;
        if back {
            self.loops |= target == self.top;
            if let Around::Loop(ctx) = self.around {
                let mut refill = String::new();
                self.box_all(&mut refill, st, self.fa.live_in[target]);
                ctx.backedge(&mut refill, pc);
                let _ = write!(out, "if (__builtin_expect(budget <= 1u, 0)) {{ {refill} }} else --budget; ");
            } else {
                out.push_str("--budget; ");
            }
        }
        if !self.emit {
            let mut st = st.clone();
            st.started |= back;
            self.join(target, &st);
            return;
        }
        let to = self.states[&target].0.clone();
        for r in self.fa.live_in[target].iter() {
            let _ = match (st.form(r), to.form(r)) {
                (Form::Int(..), Form::Dbl) => write!(out, "_d{r} = (double)_i{r}; "),
                (_, Form::Box) => {
                    let mut one = RegSet::EMPTY;
                    one.insert(r);
                    self.box_all(out, st, one);
                    Ok(())
                }
                _ => Ok(()),
            };
        }
        out.push_str(&self.go(Some(idx), target));
    }

    fn walk(&mut self, out: &mut String, from: usize, to: usize) {
        let mut st: Option<State> = None;
        for idx in from..=to {
            let fa = self.fa;
            let inst = &fa.insts[idx];
            if idx == from || fa.cfg_label_pcs.contains(&inst.pc) || self.back_jumps.contains(&(idx - 1)) {
                if let Some(st) = st.take() {
                    self.edge(out, idx - 1, &st, idx);
                }
                st = self.states.get(&idx).map(|s| s.0.clone());
                if st.is_some() {
                    let copy = if self.twin.is_some() { 'G' } else { 'F' };
                    let _ = writeln!(out, "{copy}{}_{}: ;", self.top, inst.pc);
                    // Every way in tests the kinds, and nothing in the loop changes them.
                    if self.twin == Some(idx) {
                        let _ = writeln!(out, "    FM_KNOWN(({}) == 0u);", kinds(&self.twins[&idx].1));
                    }
                }
            }
            let Some(cur) = &mut st else { continue };
            self.before = cur.clone();
            if !self.step(out, idx, inst, cur) {
                st = None;
            }
        }
        if let Some(st) = st {
            self.edge(out, to, &st, to + 1);
        }
    }

    /// Open the array in `reg`. Later uses of the same value share the base, length and kind.
    fn array(&mut self, out: &mut String, idx: usize, st: &mut State, reg: u8) -> u8 {
        let write = self.written.contains(reg);
        if let Some(&(local, w)) = st.arrays.get(&st.value(reg))
            && (w || !write)
        {
            return local;
        }
        self.fail(out, idx, &format!("!FM_OPEN(r{reg}, {}, _a{reg})", u8::from(write)));
        st.arrays.retain(|_, a| a.0 != reg);
        st.arrays.insert(st.value(reg), (reg, write));
        self.opened.insert(reg);
        reg
    }

    /// A register as a C double. A boxed number is unboxed for all registers that hold it.
    fn f64(&mut self, out: &mut String, idx: usize, st: &mut State, reg: u8) -> String {
        match st.form(reg) {
            Form::Int(..) | Form::Bool => format!("(double)_i{reg}"),
            Form::Dbl => format!("_d{reg}"),
            Form::Dead | Form::Box => {
                self.fail(out, idx, &format!("r{reg} >= FIRST_TAG_BITS"));
                let value = st.value(reg);
                for r in 0..st.forms.len() {
                    if st.values[r] == value && st.forms[r] == Form::Box {
                        let _ = writeln!(out, "    _d{r} = u64_to_f64(r{r});");
                        st.forms[r] = Form::Dbl;
                    }
                }
                format!("_d{reg}")
            }
        }
    }

    /// A register that has to hold a number, not only convert to one, as a C integer or double.
    fn number(&mut self, out: &mut String, idx: usize, st: &mut State, reg: u8) -> (&'static str, String) {
        if st.form(reg) == Form::Bool {
            self.fail(out, idx, "1");
        }
        match st.form(reg) {
            Form::Int(..) => ("int", format!("_i{reg}")),
            _ => ("f64", self.f64(out, idx, st, reg)),
        }
    }

    /// A register as a C int32, after `ToInt32`.
    fn bits(&mut self, out: &mut String, idx: usize, st: &mut State, reg: u8) -> String {
        match st.form(reg) {
            Form::Int(..) | Form::Bool => format!("(int32_t)_i{reg}"),
            _ => format!("js_to_i32({})", self.f64(out, idx, st, reg)),
        }
    }

    /// A register as a C integer that is equal to it.
    fn index(&mut self, out: &mut String, idx: usize, st: &mut State, key: u8) -> String {
        if let Form::Int(..) = st.form(key) {
            return format!("_i{key}");
        }
        let d = self.number(out, idx, st, key).1;
        // ToUint32 rejects -0 nowhere, and index -0 is 0.
        let _ = writeln!(out, "    int64_t _k{idx} = (uint32_t)js_to_i32({d});");
        self.fail(out, idx, &format!("(double)_k{idx} != {d}"));
        format!("_k{idx}")
    }

    /// Define `dst` by an integer expression, or by a double one if it can leave the exact range.
    #[allow(clippy::too_many_arguments)]
    fn arithmetic(&mut self, out: &mut String, idx: usize, st: &mut State, dst: u8, op: char, a: u8, b: u8) {
        let ints = |st: &State, r| match st.form(r) {
            Form::Int(lo, hi) => Some((lo, hi)),
            Form::Bool => Some((0, 1)),
            _ => None,
        };
        let want = self.demand.after(idx, dst);
        if let (Some(x), Some(y)) = (ints(st, a), ints(st, b)) {
            let wide = |v: (i64, i64)| (i128::from(v.0), i128::from(v.1));
            let ((al, ah), (bl, bh)) = (wide(x), wide(y));
            let (lo, hi) = match op {
                '+' => (al + bl, ah + bh),
                '-' => (al - bh, ah - bl),
                _ => products(x, y),
            };
            // 0 * -1 is -0.
            let has = |v: (i64, i64)| v.0 <= 0 && v.1 >= 0;
            let minus = op == '*' && want & demand::SIGN != 0 && (has(x) && y.0 < 0 || has(y) && x.0 < 0);
            let exact = range(lo, hi);
            if exact.is_some() && !minus || integer(want) {
                let name = match op {
                    '+' => "add",
                    '-' => "sub",
                    _ => "mul",
                };
                let form = if let Some(form) = exact {
                    let _ = writeln!(out, "    int64_t _t{idx} = _i{a} {op} _i{b};");
                    form
                } else {
                    let _ = writeln!(out, "    int64_t _t{idx};");
                    self.fail(out, idx, &format!("__builtin_{name}_overflow(_i{a}, _i{b}, &_t{idx}) || ((uint64_t)_t{idx} + {WIDE}u) >> 49"));
                    Form::Int(-WIDE, WIDE)
                };
                if minus {
                    self.fail(out, idx, &format!("_t{idx} == 0 && (_i{a} < 0 || _i{b} < 0)"));
                }
                let _ = writeln!(out, "    _i{dst} = _t{idx};");
                st.set(dst, form, fresh(idx, dst));
                return;
            }
        }
        let (x, y) = (self.f64(out, idx, st, a), self.f64(out, idx, st, b));
        let _ = writeln!(out, "    _d{dst} = {x} {op} {y};");
        st.set(dst, Form::Dbl, fresh(idx, dst));
    }

    fn add_const(&mut self, out: &mut String, idx: usize, st: &mut State, dst: u8, src: u8, imm: i8) {
        if let Form::Int(lo, hi) = st.form(src) {
            let (lo, hi) = (i128::from(lo) + i128::from(imm), i128::from(hi) + i128::from(imm));
            let form = range(lo, hi).unwrap_or(Form::Int(-WIDE, WIDE));
            let _ = writeln!(out, "    int64_t _t{idx} = _i{src} + ({imm});");
            if range(lo, hi).is_none() {
                self.fail(out, idx, &format!("((uint64_t)_t{idx} + {WIDE}u) >> 49"));
            }
            let _ = writeln!(out, "    _i{dst} = _t{idx};");
            st.set(dst, form, fresh(idx, dst));
            return;
        }
        let x = self.f64(out, idx, st, src);
        let _ = writeln!(out, "    _d{dst} = {x} + (double)({imm});");
        st.set(dst, Form::Dbl, fresh(idx, dst));
    }

    fn copy(&mut self, out: &mut String, st: &mut State, dst: u8, src: u8) {
        let form = st.form(src);
        if dst != src {
            let _ = match form {
                Form::Int(..) | Form::Bool => writeln!(out, "    _i{dst} = _i{src};"),
                Form::Dbl => writeln!(out, "    _d{dst} = _d{src};"),
                Form::Dead | Form::Box => writeln!(out, "    r{dst} = r{src};"),
            };
        }
        st.set(dst, form, st.value(src));
    }

    fn constant(&mut self, out: &mut String, idx: usize, st: &mut State, dst: u8, d: f64) {
        let form = if d == d.trunc() && d.abs() <= EXACT as f64 && (d != 0.0 || d.is_sign_positive()) {
            let _ = writeln!(out, "    _i{dst} = {}LL;", d as i64);
            Form::Int(d as i64, d as i64)
        } else {
            let bits = crate::loop_opt::canonical_f64_bits(d);
            let _ = writeln!(out, "    _d{dst} = u64_to_f64(UINT64_C(0x{bits:016x}));");
            Form::Dbl
        };
        st.set(dst, form, fresh(idx, dst));
    }

    /// Define `dst` by a 32-bit operator.
    #[allow(clippy::too_many_arguments)]
    fn bit_result(&mut self, out: &mut String, idx: usize, st: &mut State, dst: u8, expr: &str, lo: i64, hi: i64) {
        let _ = writeln!(out, "    _i{dst} = {expr};");
        st.set(dst, Form::Int(lo, hi), fresh(idx, dst));
    }

    #[allow(clippy::too_many_arguments)]
    fn bit_op(&mut self, out: &mut String, idx: usize, st: &mut State, dst: u8, op: &str, a: u8, b: u8) {
        let int = |st: &State, r| match st.form(r) {
            Form::Int(lo, hi) if lo >= i64::from(i32::MIN) && hi <= i64::from(i32::MAX) => (lo, hi),
            _ => (i64::from(i32::MIN), i64::from(i32::MAX)),
        };
        let (x, y) = (int(st, a), int(st, b));
        let (p, q) = (self.bits(out, idx, st, a), self.bits(out, idx, st, b));
        if let (">>" | "<<" | ">>>", (k, l)) = (op, y)
            && k == l
        {
            return self.shift(out, idx, st, dst, a, op, (k & 31) as u32);
        }
        let (lo, hi) = match op {
            "&" if x.0 >= 0 && y.0 >= 0 => (0, x.1.min(y.1)),
            "&" if x.0 >= 0 => (0, x.1),
            "&" if y.0 >= 0 => (0, y.1),
            "|" | "^" if x.0 >= 0 && y.0 >= 0 => (0, (x.1.max(y.1) as u64 + 1).next_power_of_two() as i64 - 1),
            ">>" => (x.0.min(0), x.1.max(0)),
            ">>>" => (0, i64::from(u32::MAX)),
            _ => (i64::from(i32::MIN), i64::from(i32::MAX)),
        };
        let expr = match op {
            "<<" => format!("(int32_t)((uint32_t){p} << ({q} & 31))"),
            ">>>" => format!("(uint32_t){p} >> ({q} & 31)"),
            ">>" => format!("{p} >> ({q} & 31)"),
            _ => format!("{p} {op} {q}"),
        };
        self.bit_result(out, idx, st, dst, &expr, lo, hi);
    }

    #[allow(clippy::too_many_arguments)]
    fn shift(&mut self, out: &mut String, idx: usize, st: &mut State, dst: u8, src: u8, op: &str, k: u32) {
        let (lo, hi) = match st.form(src) {
            Form::Int(lo, hi) if lo >= i64::from(i32::MIN) && hi <= i64::from(i32::MAX) => (lo, hi),
            _ => (i64::from(i32::MIN), i64::from(i32::MAX)),
        };
        let x = self.bits(out, idx, st, src);
        let (expr, lo, hi) = match op {
            "<<" if lo << k >= i64::from(i32::MIN) && hi << k <= i64::from(i32::MAX) => {
                (format!("(int32_t)((uint32_t){x} << {k})"), lo << k, hi << k)
            }
            "<<" => (format!("(int32_t)((uint32_t){x} << {k})"), i32::MIN.into(), i32::MAX.into()),
            ">>" => (format!("{x} >> {k}"), lo >> k, hi >> k),
            _ if lo >= 0 => (format!("(uint32_t){x} >> {k}"), lo >> k, hi >> k),
            _ => (format!("(uint32_t){x} >> {k}"), 0, i64::from(u32::MAX >> k)),
        };
        self.bit_result(out, idx, st, dst, &expr, lo, hi);
    }

    /// A C condition for a relation between two numbers, and what a branch on it can learn.
    fn relation(&mut self, out: &mut String, idx: usize, st: &mut State, op: &'static str, a: u8, b: u8) -> (String, Option<Cmp>) {
        if let (Form::Int(al, ah), Form::Int(bl, bh)) = (st.form(a), st.form(b)) {
            let sides = [(st.value(a), al, ah), (st.value(b), bl, bh)];
            return (format!("_i{a} {op} _i{b}"), Some(Cmp { result: 0, op, sides }));
        }
        let (x, y) = (self.f64(out, idx, st, a), self.f64(out, idx, st, b));
        (format!("{x} {op} {y}"), None)
    }

    /// Both ways of a conditional branch.
    #[allow(clippy::too_many_arguments)]
    fn branch(&mut self, out: &mut String, idx: usize, st: &mut State, cond: &str, cmp: Option<Cmp>, target: usize, negate: bool) {
        let mut taken = st.clone();
        if let Some(cmp) = cmp {
            for (state, holds) in [(&mut taken, !negate), (&mut *st, negate)] {
                let [a, b] = cmp.sides;
                // a < b, a <= b, b < a or b <= a
                let (less, strict) = match (cmp.op, holds) {
                    ("<", true) | (">=", false) => (true, 1),
                    ("<=", true) | (">", false) => (true, 0),
                    (">", true) | ("<=", false) => (false, 1),
                    _ => (false, 0),
                };
                let (a, b) = if less { (a, b) } else { (b, a) };
                state.narrow(a.0, i64::MIN, b.2 - strict);
                state.narrow(b.0, a.1 + strict, i64::MAX);
            }
        }
        let not = if negate { "!" } else { "" };
        let _ = write!(out, "    if ({not}({cond})) {{ ");
        let target = self.fa.pc_to_idx[&target];
        self.edge(out, idx, &taken, target);
        out.push_str("}\n");
    }

    fn truth(&self, st: &State, reg: u8) -> String {
        match st.form(reg) {
            Form::Int(..) | Form::Bool => format!("_i{reg} != 0"),
            Form::Dbl => format!("_d{reg} == _d{reg} && _d{reg} != 0.0"),
            _ => format!("inline_truthy(vm, cage, r{reg})"),
        }
    }

    /// A C condition for strict equality.
    fn same(&mut self, out: &mut String, idx: usize, st: &mut State, a: u8, b: u8) -> String {
        let (x, y) = (st.form(a), st.form(b));
        let number = |f| matches!(f, Form::Int(..) | Form::Dbl);
        if x == Form::Bool && y == Form::Bool {
            return format!("_i{a} == _i{b}");
        }
        if number(x) && number(y) {
            return if matches!((x, y), (Form::Int(..), Form::Int(..))) {
                format!("_i{a} == _i{b}")
            } else {
                format!("{} == {}", self.f64(out, idx, st, a), self.f64(out, idx, st, b))
            };
        }
        let _ = writeln!(out, "    int _e{idx} = fm_strict_eq({}, {});", boxed(st, a), boxed(st, b));
        self.fail(out, idx, &format!("_e{idx} == 2"));
        format!("_e{idx}")
    }

    fn set_bool(&mut self, out: &mut String, idx: usize, st: &mut State, dst: u8, cond: &str, cmp: Option<Cmp>) {
        let _ = writeln!(out, "    _i{dst} = {cond};");
        let value = fresh(idx, dst);
        st.set(dst, Form::Bool, value);
        st.cmp = cmp.map(|c| Cmp { result: value, ..c });
    }

    /// Define `dst` from a slot or an element in the form that its uses ask for.
    fn load(&mut self, out: &mut String, idx: usize, st: &mut State, dst: u8, scalar: bool, read: impl Fn(&str, String) -> String) {
        let want = self.demand.after(idx, dst);
        let (name, local, form) = match guess(want, scalar) {
            Form::Int(..) if want & (demand::SIGN | demand::VALUE) == 0 => ("bits", format!("_i{dst}"), INT32),
            Form::Int(..) => ("int", format!("_i{dst}"), INT32),
            Form::Dbl => ("f64", format!("_d{dst}"), Form::Dbl),
            _ => ("box", format!("r{dst}"), Form::Box),
        };
        // The destination may be read again if this leaves.
        let kind = match form {
            Form::Int(..) => "int64_t",
            Form::Dbl => "double",
            _ => "uint64_t",
        };
        let _ = writeln!(out, "    {kind} _v{idx} = 0;");
        self.fail(out, idx, &format!("!{}", read(name, format!("&_v{idx}"))));
        let _ = writeln!(out, "    {local} = _v{idx};");
        st.set(dst, form, fresh(idx, dst));
        self.open_early(out, st, dst);
    }

    /// Emit one instruction. False if control does not go on to the next one.
    fn step(&mut self, out: &mut String, idx: usize, inst: &Inst, st: &mut State) -> bool {
        if matches!(self.around, Around::Function(_)) && inst.op.jump_target().is_some_and(|t| t <= inst.pc) {
            self.fail(out, idx, "budget <= 1u");
        }
        let jump = |fa: &FuncAnalysis, pc: usize| fa.pc_to_idx[&pc];
        match inst.op {
            Mov { dst, src } => self.copy(out, st, dst, src),
            RequireObject { src } => {
                if st.form(src) == Form::Box {
                    self.fail(out, idx, &format!("r{src} == ETAG_UNDEFINED || r{src} == ETAG_NULL"));
                }
            }
            CallBuiltin { dst, bid: 549, base, argc: 1 } => {
                // ToPropertyKey is the identity for a number.
                self.number(out, idx, st, base);
                self.copy(out, st, dst, base);
            }
            IncDec { dst, old, delta: 0 } => {
                self.number(out, idx, st, old);
                self.copy(out, st, dst, old);
            }
            LoadZero(dst) => self.constant(out, idx, st, dst, 0.0),
            LoadI8 { dst, imm } => self.constant(out, idx, st, dst, imm.into()),
            LoadI32 { dst, imm } => self.constant(out, idx, st, dst, imm.into()),
            LoadConstF64 { dst, idx: c } => {
                let d = self.view().const_f64(c).unwrap_or(f64::NAN);
                self.constant(out, idx, st, dst, d);
            }
            LoadTrue(dst) | LoadFalse(dst) => {
                let v = u8::from(matches!(inst.op, LoadTrue(_)));
                self.set_bool(out, idx, st, dst, &v.to_string(), None);
            }
            LoadUndef(dst) | LoadNull(dst) => {
                let tag = if matches!(inst.op, LoadNull(_)) { "ETAG_NULL" } else { "ETAG_UNDEFINED" };
                let _ = writeln!(out, "    r{dst} = {tag};");
                st.set(dst, Form::Box, fresh(idx, dst));
            }
            AddI8N { dst, src, imm } => self.add_const(out, idx, st, dst, src, imm),
            IncDec { dst, old, delta } => self.add_const(out, idx, st, dst, old, delta),
            Add { dst, a, b } | AddN { dst, a, b } => self.arithmetic(out, idx, st, dst, '+', a, b),
            Sub { dst, a, b } | SubN { dst, a, b } => self.arithmetic(out, idx, st, dst, '-', a, b),
            Mul { dst, a, b } | MulN { dst, a, b } => self.arithmetic(out, idx, st, dst, '*', a, b),
            Div { dst, a, b } | DivN { dst, a, b } => {
                let (x, y) = (self.f64(out, idx, st, a), self.f64(out, idx, st, b));
                let _ = writeln!(out, "    _d{dst} = {x} / {y};");
                st.set(dst, Form::Dbl, fresh(idx, dst));
            }
            Mod { dst, a, b } => {
                if let (Form::Int(al, ah), Form::Int(bl, bh)) = (st.form(a), st.form(b)) {
                    if bl <= 0 && bh >= 0 {
                        self.fail(out, idx, &format!("_i{b} == 0"));
                    }
                    let _ = writeln!(out, "    int64_t _t{idx} = _i{a} % _i{b};");
                    if al < 0 && self.demand.after(idx, dst) & demand::SIGN != 0 {
                        self.fail(out, idx, &format!("_t{idx} == 0 && _i{a} < 0"));
                    }
                    let most = bl.abs().max(bh.abs()) - 1;
                    let _ = writeln!(out, "    _i{dst} = _t{idx};");
                    st.set(dst, Form::Int(al.max(-most).min(0), ah.min(most).max(0)), fresh(idx, dst));
                } else {
                    let (x, y) = (self.f64(out, idx, st, a), self.f64(out, idx, st, b));
                    let _ = writeln!(out, "    _d{dst} = aot_fmod({x}, {y});");
                    st.set(dst, Form::Dbl, fresh(idx, dst));
                }
            }
            Neg { dst, src } => {
                let want = self.demand.after(idx, dst);
                if let Form::Int(lo, hi) = st.form(src)
                    && (want & demand::SIGN == 0 || lo > 0 || hi < 0)
                {
                    let _ = writeln!(out, "    _i{dst} = -_i{src};");
                    st.set(dst, Form::Int(-hi, -lo), fresh(idx, dst));
                } else {
                    let x = self.f64(out, idx, st, src);
                    let _ = writeln!(out, "    _d{dst} = -{x};");
                    st.set(dst, Form::Dbl, fresh(idx, dst));
                }
            }
            BitAnd { dst, a, b } => self.bit_op(out, idx, st, dst, "&", a, b),
            BitOr { dst, a, b } => self.bit_op(out, idx, st, dst, "|", a, b),
            BitXor { dst, a, b } => self.bit_op(out, idx, st, dst, "^", a, b),
            Shl { dst, a, b } => self.bit_op(out, idx, st, dst, "<<", a, b),
            Shr { dst, a, b } => self.bit_op(out, idx, st, dst, ">>", a, b),
            UShr { dst, a, b } => self.bit_op(out, idx, st, dst, ">>>", a, b),
            BitNot { dst, src } => {
                let x = self.bits(out, idx, st, src);
                self.bit_result(out, idx, st, dst, &format!("~{x}"), i32::MIN.into(), i32::MAX.into());
            }
            BitAndI8N { dst, src, imm } => {
                let x = self.bits(out, idx, st, src);
                let (lo, hi) = if imm >= 0 { (0, imm.into()) } else { (i32::MIN.into(), i32::MAX.into()) };
                self.bit_result(out, idx, st, dst, &format!("{x} & ({imm})"), lo, hi);
            }
            BitAndU16N { dst, src, imm } => {
                let x = self.bits(out, idx, st, src);
                self.bit_result(out, idx, st, dst, &format!("{x} & {imm}"), 0, imm.into());
            }
            ShlI8 { dst, src, imm } => self.shift(out, idx, st, dst, src, "<<", u32::from(imm) & 31),
            ShrI8 { dst, src, imm } => self.shift(out, idx, st, dst, src, ">>", u32::from(imm) & 31),
            UShrI8 { dst, src, imm } => self.shift(out, idx, st, dst, src, ">>>", u32::from(imm) & 31),
            Not { dst, src } => {
                let cond = format!("!({})", self.truth(st, src));
                self.set_bool(out, idx, st, dst, &cond, None);
            }
            Lt { dst, a, b } | Le { dst, a, b } | Gt { dst, a, b } | Ge { dst, a, b } => {
                let op = match inst.op {
                    Lt { .. } => "<",
                    Le { .. } => "<=",
                    Gt { .. } => ">",
                    _ => ">=",
                };
                let (cond, cmp) = self.relation(out, idx, st, op, a, b);
                self.set_bool(out, idx, st, dst, &cond, cmp);
            }
            StrictEq { dst, a, b } | StrictNeq { dst, a, b } => {
                let cond = self.same(out, idx, st, a, b);
                let not = if matches!(inst.op, StrictNeq { .. }) { "!" } else { "" };
                self.set_bool(out, idx, st, dst, &format!("{not}({cond})"), None);
            }
            JLess { a, b, target } | JLessN { a, b, target } | JLeN { a, b, target } => {
                let op = if matches!(inst.op, JLeN { .. }) { "<=" } else { "<" };
                let (cond, cmp) = self.relation(out, idx, st, op, a, b);
                self.branch(out, idx, st, &cond, cmp, target, false);
            }
            IncAndJLessN { ra, rb, target } => {
                // The refill test of the branch needs the new value, so test `rb` first.
                if !matches!(st.form(rb), Form::Int(..)) {
                    self.f64(out, idx, st, rb);
                }
                self.add_const(out, idx, st, ra, ra, 1);
                let (cond, cmp) = self.relation(out, idx, st, "<", ra, rb);
                self.branch(out, idx, st, &cond, cmp, target, false);
            }
            JTrue { cond, target } | JFalse { cond, target } => {
                let cmp = st.cmp.filter(|c| c.result == st.value(cond));
                let test = self.truth(st, cond);
                self.branch(out, idx, st, &test, cmp, target, matches!(inst.op, JFalse { .. }));
            }
            JStrictEq { a, b, target } | JStrictNeq { a, b, target } => {
                let cond = self.same(out, idx, st, a, b);
                self.branch(out, idx, st, &cond, None, target, matches!(inst.op, JStrictNeq { .. }));
            }
            JStrictEqI8 { a, imm, target } | JStrictNeqI8 { a, imm, target } => {
                let cond = match st.form(a) {
                    Form::Int(..) => format!("_i{a} == ({imm})"),
                    Form::Dbl => format!("_d{a} == (double)({imm})"),
                    Form::Bool => "0".to_owned(),
                    _ => format!("r{a} < FIRST_TAG_BITS && u64_to_f64(r{a}) == (double)({imm})"),
                };
                self.branch(out, idx, st, &cond, None, target, matches!(inst.op, JStrictNeqI8 { .. }));
            }
            JTypeOf { src, tag, target } => {
                // Unboxed registers have a known type. Reading the tag of a boxed one runs no JavaScript.
                let known = match st.form(src) {
                    Form::Int(..) | Form::Dbl => Some(ibex_bc::spec::TYPEOF_TAG_NUMBER),
                    Form::Bool => Some(ibex_bc::spec::TYPEOF_TAG_BOOLEAN),
                    _ => None,
                };
                let cond = match known {
                    Some(t) => u8::from((tag & 0x7f == t) != (tag & ibex_bc::spec::TYPEOF_TAG_NEGATE != 0)).to_string(),
                    None => format!("inline_typeof_matches(vm, cage, r{src}, {tag}u)"),
                };
                self.branch(out, idx, st, &cond, None, target, false);
            }
            JNullish { cond, target } | JNotNullish { cond, target } => {
                let test = match st.form(cond) {
                    Form::Box => format!("r{cond} == ETAG_UNDEFINED || r{cond} == ETAG_NULL"),
                    _ => "0".to_owned(),
                };
                self.branch(out, idx, st, &test, None, target, matches!(inst.op, JNotNullish { .. }));
            }
            Jmp { target } | Jmp32 { target } => {
                out.push_str("    ");
                let target = jump(self.fa, target);
                self.edge(out, idx, st, target);
                out.push('\n');
                return false;
            }
            LoadCell { dst, cell } if !self.cells.contains_key(&cell) && st.form(cell) == Form::Box => {
                self.load(out, idx, st, dst, true, |form, to| format!("fm_slot_{form}(cage, rd_u32(cage + (uint32_t)r{cell} + OFF_UPVAL_VALUE), {to})"));
            }
            LoadCell { dst, cell } if self.cells.contains_key(&cell) => {
                let form = self.cells[&cell];
                let _ = match form {
                    Form::Int(..) => writeln!(out, "    _i{dst} = _ci{cell};"),
                    Form::Dbl => writeln!(out, "    _d{dst} = _cd{cell};"),
                    _ => writeln!(out, "    r{dst} = _cr{cell};"),
                };
                st.set(dst, form, 256 + u32::from(cell));
            }
            GetByVal { dst, obj, key } if st.form(obj) == Form::Box => {
                let a = self.array(out, idx, st, obj);
                self.loaded.insert(a);
                let k = self.index(out, idx, st, key);
                self.fail(out, idx, &format!("(uint64_t){k} >= _a{a}.len"));
                st.narrow(st.value(key), 0, i64::from(u32::MAX));
                self.load(out, idx, st, dst, false, |form, to| format!("fm_load_{form}(cage, &_a{a}, {k}, {to})"));
            }
            PutByVal { obj, key, val } if st.form(obj) == Form::Box => {
                let a = self.array(out, idx, st, obj);
                let k = self.index(out, idx, st, key);
                let (form, value) = self.number(out, idx, st, val);
                let store = format!("(uint64_t){k} >= _a{a}.len || !fm_store_{form}(&_a{a}, {k}, {value})");
                let leave = self.leave(idx);
                let _ = writeln!(out, "    if (__builtin_expect({store}, 0)) {{ FmArray _o = _a{a}; if (!fm_fill(vm, cage, r{obj}, &_o, {k}, {value})) {leave} _a{a} = _o; }}");
                st.narrow(st.value(key), 0, i64::from(u32::MAX));
                st.started = true;
            }
            GetLength { dst, obj } if st.form(obj) == Form::Box => {
                // Not the stored length, which can be shorter. A typed array can have an own `length`.
                self.fail(out, idx, &format!("(r{obj} & PTAG_MASK) != PTAG_OBJECT || cage[(uint32_t)r{obj}] != CELL_ARRAY"));
                let _ = writeln!(out, "    _i{dst} = rd_u32(cage + (uint32_t)r{obj} + OFF_HDR_EXTRA);");
                st.set(dst, Form::Int(0, u32::MAX.into()), fresh(idx, dst));
            }
            GetById { dst, obj, ic, .. } if st.form(obj) == Form::Box => {
                let _ = writeln!(out, "    uint32_t _s{idx} = 0;");
                self.fail(out, idx, &format!("!fm_slot(vm, cage, r{obj}, &ics[{ic}u], &_s{idx})"));
                self.load(out, idx, st, dst, true, |form, to| format!("fm_slot_{form}(cage, _s{idx}, {to})"));
            }
            GetGlobalById { dst, ic, .. } => {
                let _ = writeln!(out, "    uint32_t _s{idx} = 0;");
                self.fail(out, idx, &format!("!fm_slot(vm, cage, PTAG_OBJECT | (uint64_t)vm->global_obj, &ics[{ic}u], &_s{idx})"));
                self.load(out, idx, st, dst, true, |form, to| format!("fm_slot_{form}(cage, _s{idx}, {to})"));
            }
            PutById { obj, val, ic, .. } if st.form(obj) == Form::Box => {
                let (kind, value) = self.number(out, idx, st, val);
                self.fail(out, idx, &format!("!fm_put_{kind}(cage, r{obj}, &ics[{ic}u], {value})"));
                st.started = true;
            }
            _ => {
                let go_on = self.call_step(out, idx, inst, st);
                let returned = matches!(self.around, Around::Function(_)) && matches!(inst.op, Ret(_) | RetUndef);
                if !go_on && !returned {
                    let leave = self.leave(idx);
                    let _ = writeln!(out, "    {leave}");
                }
                return go_on;
            }
        }
        true
    }
}

/// Does a loop do enough work on numbers and elements to pay for its typed copy? A walk over
/// properties gains little, and in large functions its copy costs more compile time than it saves.
pub(crate) fn worth_it(insts: &[Inst], typed_call: impl Fn(&Inst) -> bool) -> bool {
    let (mut elements, mut numbers, mut properties) = (0, 0, 0);
    for inst in insts {
        match inst.op {
            GetByVal { .. } | PutByVal { .. } => elements += 1,
            Add { .. } | AddN { .. } | Sub { .. } | SubN { .. } | Mul { .. } | MulN { .. } | Div { .. } | DivN { .. } | Mod { .. } | Neg { .. } => numbers += 1,
            BitAnd { .. } | BitOr { .. } | BitXor { .. } | Shl { .. } | Shr { .. } | UShr { .. } | BitNot { .. } => numbers += 1,
            BitAndI8N { .. } | BitAndU16N { .. } | ShlI8 { .. } | ShrI8 { .. } | UShrI8 { .. } => numbers += 1,
            GetById { .. } | GetGlobalById { .. } | PutById { .. } | GetLength { .. } => properties += 1,
            _ if typed_call(inst) => elements += 1,
            _ => {}
        }
    }
    elements > 0 && elements + numbers >= properties
}

/// Is the array of register `a` open in its own local?
fn holds_own(st: &State, a: u8) -> bool {
    st.arrays.get(&st.value(a)).is_some_and(|o| o.0 == a)
}

fn kinds(arrays: &[u8]) -> String {
    arrays.iter().map(|a| format!("_a{a}.kind")).collect::<Vec<_>>().join(" | ")
}

/// The form of a value that comes in one of two forms.
fn merge(a: Form, b: Form) -> Form {
    match (a, b) {
        (a, b) if a == b => a,
        (Form::Dead, _) | (_, Form::Dead) => Form::Dead,
        (Form::Int(a, b), Form::Int(c, d)) => Form::Int(a.min(c), b.max(d)),
        (Form::Int(..) | Form::Dbl, Form::Int(..) | Form::Dbl) => Form::Dbl,
        _ => Form::Box,
    }
}

fn boxed(st: &State, r: u8) -> String {
    match st.form(r) {
        Form::Int(..) => format!("f64_to_u64((double)_i{r})"),
        Form::Dbl => format!("f64_to_u64(_d{r})"),
        Form::Bool => format!("(ETAG_BOOL | (uint64_t)_i{r})"),
        Form::Dead | Form::Box => format!("r{r}"),
    }
}

fn fresh(idx: usize, dst: u8) -> u32 {
    ((idx as u32 + 1) << 10 | 1 << 9 | u32::from(dst)) << 1
}

/// Does a use need this number as an integer?
fn integer(want: u16) -> bool {
    want & (demand::INDEX | demand::STEP) != 0 || want & demand::BITS != 0 && want & demand::COMPARE == 0
}

/// The form to ask for where a boxed value enters.
fn guess(want: u16, scalar: bool) -> Form {
    use demand::*;
    if want & (NUMBER | BITS | INDEX | COMPARE | STEP) == 0 {
        Form::Box
    } else if want & INDEX != 0 || want & BITS != 0 && want & COMPARE == 0 || scalar && want & (STEP | LIMIT) != 0 {
        INT32
    } else {
        Form::Dbl
    }
}
