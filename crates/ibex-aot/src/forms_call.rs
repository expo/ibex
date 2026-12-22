//! Calls in typed loops.
//!
//! A function that a typed loop may call gets a typed copy of its whole body. Like the loop, the copy
//! never starts a collection, so the caller keeps its arrays open. It takes and returns unboxed numbers and needs
//! no frame. If a guess fails before the copy has done anything, the caller makes the ordinary call. Later, the copy
//! writes its registers to the frame that the call would have had, and the rest of the function runs there.

use super::*;
use crate::PreparedModule;

const MAX_PARAMS: u16 = 8;

pub struct Leaf {
    params: Vec<Form>,
    ret: Form,
    regs: u16,
    pub(crate) code: String,
    /// Where the rest of the function can start.
    pub(crate) exits: BTreeSet<usize>,
}

/// Typed functions, and those that each call site in a loop can reach: `(function, pc)`.
#[derive(Default)]
pub struct Leaves {
    pub(crate) fns: BTreeMap<u32, Leaf>,
    pub(crate) calls: BTreeMap<(u32, usize), Vec<u32>>,
}

pub(crate) fn leaves(module: &PreparedModule<'_>, prefix: &str) -> Leaves {
    let mut out = Leaves::default();
    let mut tried = BTreeSet::new();
    for fa in module.analyses.iter().flatten().filter(|fa| fa.has_loops) {
        let mut inside = vec![false; fa.insts.len()];
        for (i, inst) in fa.insts.iter().enumerate() {
            if let Some(target) = inst.op.jump_target().filter(|&t| t <= inst.pc) {
                let top = fa.pc_to_idx[&target];
                let call = |inst: &Inst| !targets(module, fa, fa.pc_to_idx[&inst.pc]).is_empty();
                if super::worth_it(&fa.insts[top..=i], call) {
                    inside[top..=i].fill(true);
                }
            }
        }
        for idx in (0..fa.insts.len()).filter(|&i| inside[i]) {
            let mut ids = targets(module, fa, idx);
            for &id in &ids {
                if tried.insert(id)
                    // Without a loop the call costs little next to the copies it needs. A copy that calls
                    // would leave there.
                    && let Some(leaf) = module.analyses[id as usize].as_ref().filter(|fa| fa.has_loops && !calls(fa)).and_then(|fa| leaf(module, fa, prefix))
                {
                    out.fns.insert(id, leaf);
                }
            }
            ids.retain(|id| out.fns.contains_key(id));
            if !ids.is_empty() {
                out.calls.insert((fa.fn_id, fa.insts[idx].pc), ids);
            }
        }
    }
    out
}

fn calls(fa: &FuncAnalysis) -> bool {
    fa.insts.iter().any(|i| {
        matches!(i.op, Call { .. } | Call0 { .. } | Call1 { .. } | Call2 { .. } | Call3 { .. } | CallThis0 { .. } | CallThis1 { .. } | CallThis2 { .. })
            || matches!(i.op, CallProp0 { .. } | CallProp1 { .. } | CallProp2 { .. } | Construct { .. })
    })
}

/// Functions that a call may reach. The code checks the callee, so this is only a guess.
fn targets(module: &PreparedModule<'_>, fa: &FuncAnalysis, idx: usize) -> Vec<u32> {
    let by_name = |atom: u16| module.method_targets.candidates(atom).iter().copied().take(4).collect::<Vec<_>>();
    match fa.insts[idx].op {
        CallProp0 { atom, .. } | CallProp1 { atom, .. } | CallProp2 { atom, .. } => by_name(atom),
        Call { base: callee, .. }
        | Call0 { callee, .. }
        | Call1 { callee, .. }
        | Call2 { callee, .. }
        | Call3 { callee, .. }
        | CallThis0 { callee, .. }
        | CallThis1 { callee, .. }
        | CallThis2 { callee, .. } => {
            // Follow the register back to where the function came from, as ordinary calls do.
            let (mut reg, mut at) = (callee, idx);
            for _ in 0..4 {
                let Some(i) = fa.insts[..at].iter().rposition(|i| op_use_def(i.op, fa.meta.num_regs).1.contains(reg)) else { break };
                let upval = |slot: u8| module.upval_fn_hints.get(&(fa.fn_id, slot)).copied().into_iter().collect();
                match fa.insts[i].op {
                    GetById { atom, .. } => return by_name(atom),
                    GetGlobalById { atom, .. } => {
                        let name = module.view.string_entry(atom.into()).map(|s| s.raw);
                        return name.and_then(|n| module.unique_fn_by_name.get(n)).copied().into_iter().collect();
                    }
                    NewClosure { fn_id, .. } | NewClosure1 { fn_id, .. } => return vec![fn_id.into()],
                    GetUpval { idx: slot, .. } => return upval(slot),
                    GetUpvals { dst, start, .. } => return upval(start + (reg - dst)),
                    LoadCell { cell, .. } => reg = cell,
                    Mov { src, .. } => reg = src,
                    _ => break,
                }
                at = i;
            }
            Vec::new()
        }
        _ => Vec::new(),
    }
}

fn leaf(module: &PreparedModule<'_>, fa: &FuncAnalysis, prefix: &str) -> Option<Leaf> {
    let no = ibex_bc::FUNC_FLAG_ASYNC | ibex_bc::FUNC_FLAG_GENERATOR | ibex_bc::FUNC_FLAG_NEEDS_ARGC | ibex_bc::FUNC_FLAG_CLASS_CTOR;
    let params = fa.meta.num_params;
    if fa.meta.flags & no != 0
        || !fa.handlers.is_empty()
        || fa.meta.num_regs > 64
        || params > MAX_PARAMS.min(fa.meta.num_regs)
        || fa.insts.len() > 400
        || fa.live_in[0].iter().any(|r| u16::from(r) >= params)
    {
        return None;
    }
    let demand = demand::analyze(fa);
    let mut f = Forms::new(Around::Function(&module.view), fa, &demand, 0, fa.insts.len() - 1)?;
    f.settle()?;
    let ret = f.ret?;
    let body = f.body();

    let id = fa.fn_id;
    let entry = &f.states[&0].0;
    let params: Vec<Form> = (0..params as u8).map(|r| entry.form(r)).collect();
    let mut code = format!(
        "static inline __attribute__((unused)) uint32_t {prefix}_fm_{id}(VmState *vm, uint8_t *cage, uint32_t *fuel, uint64_t *frame, uint64_t cl, uint64_t tv"
    );
    for (r, form) in params.iter().enumerate() {
        let _ = write!(code, ", {} p{r}", c_type(*form));
    }
    let _ = writeln!(code, ", {} *ret) {{\n    const Pic4 *ics = vm->funcs[{id}u].ics; uint32_t budget = *fuel - 1u;", c_type(ret));
    for r in 0..fa.meta.num_regs {
        let _ = writeln!(code, "    uint64_t r{r} = ETAG_UNDEFINED;");
    }
    f.locals(&mut code);
    for (r, form) in params.iter().enumerate() {
        let _ = writeln!(code, "    {} = p{r};", local(*form, r as u8));
    }
    for r in f.invariant_arrays.iter() {
        let w = u8::from(f.written.contains(r));
        let _ = writeln!(code, "    if (!FM_OPEN(r{r}, {w}, _a{r})) return 0;");
    }
    f.twin = None;
    let _ = writeln!(code, "    {}", f.go(None, 0));
    code += &body;
    let mut exits = BTreeSet::new();
    for (idx, st) in &f.exits {
        let _ = write!(code, "X0_{idx}: ");
        if st.started {
            let pc = fa.insts[*idx].pc;
            let _ = write!(code, "fill_undef_regs(frame, 0u, {}u); ", fa.meta.num_regs);
            for r in fa.live_in[*idx].iter() {
                let _ = write!(code, "frame[{r}] = {}; ", boxed(st, r));
            }
            let _ = writeln!(code, "*fuel = budget; return {}u;", pc + 2);
            exits.insert(pc);
        } else {
            code.push_str("return 0;\n");
        }
    }
    code.push_str("}\n");
    Some(Leaf { params, ret, regs: fa.meta.num_regs, code, exits })
}

fn c_type(form: Form) -> &'static str {
    match form {
        Form::Int(..) => "int64_t",
        Form::Dbl => "double",
        _ => "uint64_t",
    }
}

fn local(form: Form, r: u8) -> String {
    match form {
        Form::Int(..) => format!("_i{r}"),
        Form::Dbl => format!("_d{r}"),
        _ => format!("r{r}"),
    }
}

impl Forms<'_> {
    pub(super) fn view(&self) -> &ibex_bc::ModuleView<'_> {
        match self.around {
            Around::Loop(ctx) => ctx.view,
            Around::Function(view) => view,
        }
    }

    /// Open an array where its register is defined, often outside the loop that uses it. If that
    /// fails, its length is 0 and the first access leaves.
    pub(super) fn open_early(&mut self, out: &mut String, st: &mut State, reg: u8) {
        if !self.arrays.contains(reg) || st.form(reg) != Form::Box || st.arrays.contains_key(&st.value(reg)) {
            return;
        }
        let write = self.written.contains(reg);
        let _ = writeln!(out, "    (void)FM_OPEN(r{reg}, {}, _a{reg});", u8::from(write));
        st.arrays.retain(|_, a| a.0 != reg);
        st.arrays.insert(st.value(reg), (reg, write));
        self.opened.insert(reg);
    }

    /// Calls and returns. False if control does not go on.
    pub(super) fn call_step(&mut self, out: &mut String, idx: usize, inst: &Inst, st: &mut State) -> bool {
        let (this, closure) = match self.around {
            Around::Loop(_) => ("fp->this_val", "fp->closure"),
            Around::Function(_) => ("tv", "cl"),
        };
        match inst.op {
            LoadThis(dst) => {
                let _ = writeln!(out, "    r{dst} = {this};");
                st.set(dst, Form::Box, fresh(idx, dst));
            }
            GetUpval { dst, idx: slot } => self.upvals(out, idx, st, closure, dst, slot, 1),
            GetUpvals { dst, start, count } => self.upvals(out, idx, st, closure, dst, start, count),
            Ret(_) | RetUndef if matches!(self.around, Around::Function(_)) => {
                let (form, value) = match inst.op {
                    Ret(r) => (st.form(r), boxed(st, r)),
                    _ => (Form::Box, "ETAG_UNDEFINED".to_owned()),
                };
                let form = if form == Form::Bool { Form::Box } else { form };
                let ret = self.ret.map_or(form, |old| merge(old, form));
                self.changed |= self.ret != Some(ret);
                self.ret = Some(ret);
                let value = match (ret, inst.op) {
                    (Form::Int(..), Ret(r)) => format!("_i{r}"),
                    (Form::Dbl, Ret(r)) => self.f64(out, idx, st, r),
                    _ => value,
                };
                let _ = writeln!(out, "    *ret = {value}; *fuel = budget; return 1u;");
                return false;
            }
            Call { .. } | Call0 { .. } | Call1 { .. } | Call2 { .. } | Call3 { .. } | CallThis0 { .. } | CallThis1 { .. } | CallThis2 { .. } => {
                let undef = || "ETAG_UNDEFINED".to_owned();
                let (dst, callee, tv, args) = match inst.op {
                    Call { dst, base, argc } => (dst, base, boxed(st, base + 1), (0..argc).map(|k| base + 2 + k).collect()),
                    Call0 { dst, callee } => (dst, callee, undef(), vec![]),
                    Call1 { dst, callee, a0 } => (dst, callee, undef(), vec![a0]),
                    Call2 { dst, callee, a0, a1 } => (dst, callee, undef(), vec![a0, a1]),
                    Call3 { dst, callee, a0, a1, a2 } => (dst, callee, undef(), vec![a0, a1, a2]),
                    CallThis0 { dst, callee, this_r } => (dst, callee, boxed(st, this_r), vec![]),
                    CallThis1 { dst, callee, this_r, a0 } => (dst, callee, boxed(st, this_r), vec![a0]),
                    CallThis2 { dst, callee, this_r, a0, a1 } => (dst, callee, boxed(st, this_r), vec![a0, a1]),
                    _ => unreachable!(),
                };
                // An unboxed register has a newer value than its boxed one.
                if st.form(callee) != Form::Box {
                    return false;
                }
                return self.call(out, idx, inst, st, dst, &format!("r{callee}"), &tv, &args);
            }
            CallProp0 { dst, obj, ic, .. } => return self.call_prop(out, idx, inst, st, dst, obj, ic, &[]),
            CallProp1 { dst, obj, a0, ic, .. } => return self.call_prop(out, idx, inst, st, dst, obj, ic, &[a0]),
            CallProp2 { dst, obj, a0, a1, ic, .. } => return self.call_prop(out, idx, inst, st, dst, obj, ic, &[a0, a1]),
            _ => return false,
        }
        true
    }

    #[allow(clippy::too_many_arguments)]
    fn upvals(&mut self, out: &mut String, idx: usize, st: &mut State, closure: &str, dst: u8, start: u8, count: u8) {
        for j in 0..count {
            let r = dst + j;
            let _ = writeln!(out, "    r{r} = unpack_sv(cage, rd_u32(cage + (uint32_t){closure} + 24u + {}u * 4u));", start + j);
            st.set(r, Form::Box, fresh(idx, r));
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn call_prop(&mut self, out: &mut String, idx: usize, inst: &Inst, st: &mut State, dst: u8, obj: u8, ic: u8, args: &[u8]) -> bool {
        if st.form(obj) != Form::Box || self.targets(inst).is_empty() {
            return false;
        }
        let _ = writeln!(out, "    uint32_t _s{idx} = 0;");
        self.fail(out, idx, &format!("!fm_slot(vm, cage, r{obj}, &ics[{ic}u], &_s{idx})"));
        let tv = boxed(st, obj);
        self.call(out, idx, inst, st, dst, &format!("unpack_sv(cage, _s{idx})"), &tv, args)
    }

    fn targets(&self, inst: &Inst) -> Vec<u32> {
        match self.around {
            Around::Loop(ctx) => ctx.hints.leaves.calls.get(&(self.fa.fn_id, inst.pc)).cloned().unwrap_or_default(),
            // One frame is all that a caller sets aside.
            Around::Function(_) => Vec::new(),
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn call(&mut self, out: &mut String, idx: usize, inst: &Inst, st: &mut State, dst: u8, callee: &str, tv: &str, args: &[u8]) -> bool {
        let Around::Loop(ctx) = self.around else { return false };
        let fns = &ctx.hints.leaves.fns;
        let mut ids = self.targets(inst);
        ids.retain(|id| fns[id].params.len() <= args.len());
        let Some(ret) = ids.iter().map(|id| fns[id].ret).reduce(merge) else { return false };
        let (prefix, next) = (ctx.prefix, inst.pc + inst.len);
        let regs = ids.iter().map(|id| usize::from(fns[id].regs)).max().unwrap_or(0).max(args.len());
        let _ = writeln!(out, "    uint64_t _c{idx} = {callee}; uint32_t _f{idx} = fm_callee(vm, cage, fp, _c{idx}, {regs}), _l{idx} = budget, _st{idx} = 0; {} _v{idx} = 0;", c_type(ret));
        self.fail(out, idx, "budget <= 1u");
        out.push_str("    ");
        for id in &ids {
            let f = &fns[id];
            let _ = writeln!(out, "if (_f{idx} == {id}u && vm->funcs[{id}u].aot_fn == {prefix}_fn_{id} && vm->funcs[{id}u].code) {{");
            let mut list = String::new();
            for (k, (&want, &r)) in f.params.iter().zip(args).enumerate() {
                let name = format!("_p{idx}_{k}");
                let number = match st.form(r) {
                    Form::Dbl => format!("_d{r}"),
                    _ => format!("u64_to_f64(r{r})"),
                };
                let value = match (want, st.form(r)) {
                    (Form::Int(..), Form::Int(lo, hi)) => {
                        if lo < i32::MIN.into() || hi > i32::MAX.into() {
                            self.fail(out, idx, &format!("_i{r} != (int32_t)_i{r}"));
                        }
                        format!("_i{r}")
                    }
                    (Form::Dbl, Form::Int(..)) => format!("(double)_i{r}"),
                    (Form::Int(..) | Form::Dbl, form) => {
                        if form != Form::Dbl {
                            self.fail(out, idx, &format!("{} >= FIRST_TAG_BITS", boxed(st, r)));
                        }
                        if want == Form::Dbl {
                            number
                        } else {
                            let _ = writeln!(out, "    int64_t {name};");
                            self.fail(out, idx, &format!("!fm_exact({number}, &{name})"));
                            name
                        }
                    }
                    _ => boxed(st, r),
                };
                let _ = write!(list, "{value}, ");
            }
            let _ = writeln!(out, "        {} _r{idx} = 0;", c_type(f.ret));
            let _ = writeln!(out, "        _st{idx} = {prefix}_fm_{id}(vm, cage, &_l{idx}, fp->regs + fp->num_regs, _c{idx}, {tv}, {list}&_r{idx});");
            let value = match (f.ret, ret) {
                (Form::Int(..), Form::Box) => format!("f64_to_u64((double)_r{idx})"),
                (Form::Dbl, Form::Box) => format!("f64_to_u64(_r{idx})"),
                _ => format!("_r{idx}"),
            };
            let _ = writeln!(out, "        _v{idx} = {value};");
            out.push_str("    } else ");
        }
        out.push_str("{}\n");
        self.fail(out, idx, &format!("_st{idx} == 0u"));
        let _ = writeln!(out, "    budget = _l{idx};");
        // The callee stopped in the middle, so the loop continues in ordinary code after the call.
        let mut live = self.fa.live_after[idx];
        live.remove(dst);
        let _ = write!(out, "    if (__builtin_expect(_st{idx} != 1u, 0)) {{ _tries_f{} = 4u; ", self.entry);
        self.box_all(out, st, live);
        ctx.spill(out, live, inst.pc);
        let _ = write!(out, " uint64_t _cret = ETAG_UNDEFINED; int32_t (*_rest)(VmState *, CallFrame *, uint64_t *) = ");
        for id in ids.iter().filter(|id| !fns[id].exits.is_empty()) {
            let _ = write!(out, "_f{idx} == {id}u ? {prefix}_rest_{id} : ");
        }
        let _ = write!(out, "NULL; int32_t _cst = fm_finish(vm, fp, _c{idx}, {tv}, {next}u, {}u, {dst}u, _st{idx} - 2u, _rest, &_cret); if (_cst == DISPATCH_BUDGET) return _cst; ", args.len());
        ctx.check_call(out, idx, inst.pc, live);
        let _ = writeln!(out, " r{dst} = _cret; goto ordinary_{next}; }}");
        self.misses.insert(next);
        let _ = writeln!(out, "    {} = _v{idx};", local(ret, dst));
        st.set(dst, ret, fresh(idx, dst));
        st.started = true;
        self.open_early(out, st, dst);
        true
    }
}
