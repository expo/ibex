//! @ref LLP 0032.003#2.2 — strict equality and truth tests on live tagged values.
use super::*;

fn enabled() -> bool {
    static ENABLED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ENABLED.get_or_init(|| {
        let key = if cfg!(all(unix, feature = "jit", target_arch = "aarch64")) {
            "IBEX_JIT_NO_ARM_TAG_TESTS"
        } else {
            "IBEX_AOT_NO_ARM_EQ"
        };
        std::env::var_os(key).is_none()
    })
}

// @ref LLP 0001#3.1 — the two tags requiring a payload comparison
// occupy exactly one prefix. All other non-numbers compare by identity.
fn string_or_bigint(a: &mut Arm64Asm<'_>) {
    const {
        assert!(VAL_PTAG_MASK == 0xffff << 48);
        assert!(VAL_PTAG_STRING == 0xfffc << 48);
        assert!(VAL_PTAG_BIGINT == 0xfffd << 48);
    }
    a.lsr_x_imm(X_SCR0, 1, 49);
    a.mov_imm64(X_SCR1, VAL_PTAG_STRING >> 49);
    a.cmp_x(X_SCR0, X_SCR1);
}

// @ref LLP 0037.000#17 — require the original comparison to be the last
// live instruction. Its operands may die before any later operation.
pub(super) fn branch_only(hir: &HirFunction) -> Vec<bool> {
    if cfg!(feature = "jit") || std::env::var_os("IBEX_AOT_NO_ARM_BRANCH_FUSION").is_some() {
        return Vec::new();
    }
    let (mut uses, terms) = hir.value_use_counts();
    for &(_, value) in hir.deopts.iter().flat_map(|d| &d.reg_map) {
        uses[value.0 as usize] = 1;
    }
    let mut selected = vec![false; terms.len()];
    for block in &hir.blocks {
        let Terminator::Branch { cond, .. } = block.term else {
            continue;
        };
        let index = cond.0 as usize;
        if uses[index] != 0 || terms[index] != 1 {
            continue;
        }
        let last = block
            .insts
            .iter()
            .rev()
            .map(|id| &hir.insts[id.0 as usize])
            .find(|i| !i.dead);
        if let Some(inst) = last
            && inst.val == cond
        {
            selected[index] = match inst.op {
                HirOp::F64Cmp { .. } | HirOp::I32Cmp { .. } | HirOp::IndexRemCmp { .. } => true,
                HirOp::TaggedStrictEq { .. } | HirOp::TaggedStrictNeq { .. } => enabled(),
                _ => false,
            };
        }
    }
    selected
}

pub(super) fn conditions(op: CmpOp, float: bool) -> (ArmCond, ArmCond) {
    use ArmCond::*;
    match op {
        CmpOp::Lt if float => (Cc, Cs),
        CmpOp::Le if float => (Ls, Hi),
        CmpOp::Lt => (Lt, Ge),
        CmpOp::Le => (Le, Gt),
        CmpOp::Gt => (Gt, Le),
        CmpOp::Ge => (Ge, Lt),
        CmpOp::Eq => (Eq, Ne),
        CmpOp::Neq => (Ne, Eq),
    }
}

// @ref LLP 0037.000#23 — populated only for complete binary observations.
#[derive(Clone, Copy, Debug)]
pub struct BranchFlow {
    pub hits: [u64; 2], // true, false
    pub changes: u64,
}

impl BranchFlow {
    fn mixed(self) -> bool {
        let [a, b] = self.hits;
        let n = a.saturating_add(b);
        n >= 1000 && a.min(b).saturating_mul(8) >= n
            && self.changes.saturating_mul(8) >= n
    }
}

// @ref LLP 0037.000#21 — permute labels after allocation, keeping CFG,
// recovery, edge copies and the backedge fuel decision unchanged.
pub fn emit_with_profile(
    hir: &HirFunction, lir: &LirFunction, use_jscvt: bool, visits: &[u64],
    flows: &[Option<BranchFlow>],
) -> Result<CompiledCode, String> {
    emit_ordered(
        hir, lir, use_jscvt, visits, flows,
        #[cfg(not(feature = "jit"))]
        None,
    )
}

pub fn emit_with_visits(
    hir: &HirFunction, lir: &LirFunction, use_jscvt: bool, visits: &[u64],
) -> Result<CompiledCode, String> {
    emit_with_profile(hir, lir, use_jscvt, visits, &[])
}

// @ref LLP 0037.000#23 — a one-value join can select two already
// live inputs. Also allow a single unboxed add of a constant to the
// other input. Never speculate on a JS add, a read, a guard or fuel.
#[derive(Clone, Copy)]
struct Arm {
    via: Option<usize>,
    join: usize,
    value: ValId,
    add: Option<u64>,
}

#[derive(Default)]
pub(super) struct Choices {
    picks: Vec<Option<[Arm; 2]>>,
    skipped: Vec<bool>,
}

impl Choices {
    fn arm(h: &HirFunction, from: usize, to: usize, args: &[ValId]) -> Option<Arm> {
        if to <= from { return None; }
        if let &[value] = args {
            return Some(Arm { via: None, join: to, value, add: None });
        }
        let b = &h.blocks[to];
        if !args.is_empty() || !b.params.is_empty() || b.preds != [h.blocks[from].id] {
            return None;
        }
        let Terminator::Jump { target, args, is_backedge: false } = &b.term else { return None };
        let join = target.0 as usize;
        let &[out] = args.as_slice() else { return None };
        if join <= to { return None; }
        let mut ops = b.insts.iter().map(|id| &h.insts[id.0 as usize]).filter(|i| !i.dead);
        let (value, add) = match (ops.next(), ops.next(), ops.next()) {
            (None, None, None) => (out, None),
            (Some(k), Some(sum), None) if sum.val == out => {
                let HirOp::ConstF64(bits) = k.op else { return None };
                let HirOp::F64Bin { op: NumBinOp::Add, a, b } = sum.op else { return None };
                if b != k.val || a == k.val { return None; }
                (a, Some(bits))
            }
            _ => return None,
        };
        Some(Arm { via: Some(to), join, value, add })
    }

    fn pick(h: &HirFunction, lir: &LirFunction, bi: usize) -> Option<[Arm; 2]> {
        let Terminator::Branch {
            then_bb, then_args, else_bb, else_args,
            then_backedge: false, else_backedge: false, ..
        } = &h.blocks[bi].term else { return None };
        let l = Self::arm(h, bi, then_bb.0 as usize, then_args)?;
        let r = Self::arm(h, bi, else_bb.0 as usize, else_args)?;
        if l.join != r.join { return None; }
        let [out] = h.blocks[l.join].params[..] else { return None };
        let repr = h.val_ty(out).repr;
        if l.add.is_some() || r.add.is_some() {
            if l.add.is_some() == r.add.is_some() || l.value != r.value || repr != Repr::F64 {
                return None;
            }
        } else if l.value == r.value { return None; }
        for v in [out, l.value, r.value] {
            let loc = lir.val_loc[v.0 as usize];
            if h.val_ty(v).repr != repr || !match repr {
                Repr::F64 => matches!(loc, Loc::FpReg(_) | Loc::FpStack(_)),
                Repr::Tagged | Repr::I32 | Repr::Bool =>
                    matches!(loc, Loc::GpReg(_) | Loc::RootSlot(_) | Loc::IntStack(_)),
                _ => false,
            } { return None; }
        }
        Some([l, r])
    }

    pub(super) fn plan(
        h: &HirFunction, lir: &LirFunction, visits: &[u64], flows: &[Option<BranchFlow>],
    ) -> Self {
        if cfg!(feature = "jit") || h.has_exc_handlers { return Self::default(); }
        let guided = match std::env::var("IBEX_AOT_ARM_SELECT").as_deref() {
            Ok("1") => false,
            Ok("profile") if !flows.is_empty() => true,
            _ => return Self::default(),
        };
        #[cfg(not(feature = "jit"))]
        if lir.count_blocks { return Self::default(); }
        let mut plan = Self {
            picks: vec![None; h.blocks.len()],
            skipped: vec![false; h.blocks.len()],
        };
        for bi in 0..h.blocks.len() {
            if guided && !flows.get(bi).copied().flatten().is_some_and(BranchFlow::mixed) {
                continue;
            }
            let Some(arms) = Self::pick(h, lir, bi) else { continue };
            // A rare private arm is a good reason to leave the branch.
            // Equal marginal counts say nothing about the order of visits.
            if !visits.is_empty() && arms.iter().filter_map(|a| a.via).any(|id| {
                let n = visits[id];
                n.min(visits[bi].saturating_sub(n)).saturating_mul(8) < visits[bi]
            }) { continue; }
            for id in arms.iter().filter_map(|a| a.via) { plan.skipped[id] = true; }
            plan.picks[bi] = Some(arms);
        }
        plan
    }

    pub(super) fn folded(&self, bi: usize) -> bool {
        self.skipped.get(bi) == Some(&true)
    }
}

impl Arm64Emitter<'_> {
    fn select_join(&mut self, bi: usize, next: usize, flags: Option<ArmCond>) -> bool {
        let Some(&Some([yes, no])) = self.choices.picks.get(bi) else { return false };
        let out = self.hir.blocks[yes.join].params[0];
        let cc = flags.unwrap_or_else(|| {
            let Terminator::Branch { cond, .. } = self.hir.blocks[bi].term else { unreachable!() };
            let reg = self.gp_operand(cond, X_SCR0);
            Arm64Asm::new(&mut self.buf).cmp_w_imm(reg, 0);
            ArmCond::Ne
        });
        // Do not use the arm's allocated destination here. It can
        // overlap an input that remains live on the opposite path.
        if self.hir.val_ty(out).repr == Repr::F64 {
            let left = self.fp_operand(yes.value, D_SCR0);
            let (l, r) = if let Some(bits) = yes.add.or(no.add) {
                let mut a = Arm64Asm::new(&mut self.buf);
                a.mov_imm64(X_SCR0, bits);
                a.fmov_d_x(D_SCR1, X_SCR0);
                a.fadd_d(D_SCR1, left, D_SCR1);
                if yes.add.is_some() { (D_SCR1, left) } else { (left, D_SCR1) }
            } else {
                (left, self.fp_operand(no.value, D_SCR1))
            };
            let dest = self.fp_destination(out);
            Arm64Asm::new(&mut self.buf).fcsel_d(dest, l, r, cc);
            self.store_fp(out, dest);
        } else {
            let l = self.gp_operand(yes.value, X_SCR0);
            let r = self.gp_operand(no.value, X_SCR1);
            Arm64Asm::new(&mut self.buf).csel_x(X_SCR0, l, r, cc);
            self.store_gp(out, X_SCR0);
        }
        if yes.join != next { Arm64Asm::new(&mut self.buf).b(self.bb_labels[yes.join]); }
        true
    }
}

pub fn weighted_edges() -> bool {
    !cfg!(feature = "jit") && std::env::var("IBEX_AOT_WEIGHTED_EDGES").as_deref() == Ok("1")
}

// @ref LLP 0037.000#23 — a shared join can count both arms. A
// single-predecessor sibling gives an upper bound on the direct
// edge because the source can also exit without reaching either arm.
fn edge_weights(source: u64, hits: [u64; 2], private: [bool; 2]) -> [u64; 2] {
    let [a, b] = hits.map(|n| n.min(source));
    match private {
        [true, true] => [a, b],
        [true, false] => [a, b.min(source - a)],
        [false, true] => [a.min(source - b), b],
        [false, false] => [0, 0],
    }
}

// @ref LLP 0037.000#21 — grow traces through observed forward
// successors. Counts rank alternatives, they never suppress an edge.
// In particular, a join's frequency need not be the incoming edge count.
pub(super) fn layout(
    hir: &HirFunction, visits: &[u64], flows: &[Option<BranchFlow>],
) -> Result<Vec<usize>, String> {
    if visits.is_empty() { return Ok(Vec::new()); }
    if cfg!(feature = "jit") || visits.len() != hir.blocks.len() || visits[0] == 0 {
        return Err("invalid arm64 AOT block profile".into());
    }
    let weighted = weighted_edges();
    let mut seen = vec![false; visits.len()];
    let mut order = Vec::with_capacity(visits.len());
    for start in 0..visits.len() {
        let mut b = start;
        while !seen[b] && visits[b] != 0 {
            seen[b] = true;
            order.push(b);
            let targets = match hir.blocks[b].term {
                Terminator::Jump { target, .. } => [target, target],
                Terminator::Branch { then_bb, else_bb, .. } => [then_bb, else_bb],
                _ => break,
            };
            let ids = targets.map(|id| id.0 as usize);
            let hits = ids.map(|t| visits[t]);
            let weights = if weighted && ids[0] != ids[1] {
                flows.get(b).copied().flatten().map_or_else(
                    || edge_weights(visits[b], hits, ids.map(|t| hir.blocks[t].preds == [hir.blocks[b].id])),
                    |flow| flow.hits,
                )
            } else { hits };
            let next = ids.into_iter().zip(weights)
                .filter(|&(t, w)| t > b && !seen[t] && (w != 0 || t == b + 1))
                .max_by_key(|&(t, w)| (w, t == b + 1)).map(|(t, _)| t);
            let Some(n) = next else { break };
            b = n;
        }
    }
    order.extend((0..visits.len()).filter(|&i| !seen[i]));
    Ok(order)
}

impl Arm64Emitter<'_> {
    #[cfg(not(feature = "jit"))]
    pub(super) fn probe_block(&mut self, bi: usize) {
        // @ref LLP 0037.000#21 — count arrival, after any incoming fuel
        // and parallel moves. All allocated registers here are callee-saved.
        // The helper neither enters JS nor moves the heap. It is linked only
        // into the standalone diagnostic object, never into a host unit.
        if self.lir.count_blocks {
            let mut a = Arm64Asm::new(&mut self.buf);
            a.mov_x(0, X_VM);
            a.mov_imm64(1, u64::from(self.hir.fn_id));
            a.mov_imm64(2, bi as u64);
            a.mov_imm64(3, u64::from(self.hir.blocks[bi].bc_pc));
            self.block_calls.push(a.buf.hot.len() as u32);
            a.buf.emit_u32(0x9400_0000); // BL _ibex_census_block
        }
    }
}

impl Arm64Emitter<'_> {
    // FCMP sets C=1,Z=0,N=0,V=1 for unordered. Invert the condition
    // itself for the false edge. Swapping operands would lose NaNs.
    fn numeric_flags(&mut self, inst: &HirInst, fused: bool) -> (ArmCond, ArmCond) {
        let (op, float) = match inst.op {
            HirOp::F64Cmp { op, a, b } => {
                let (lhs, rhs) = if fused {
                    (self.fp_operand(a, D_SCR0), self.fp_operand(b, D_SCR1))
                } else {
                    self.load_fp(D_SCR0, a);
                    self.load_fp(D_SCR1, b);
                    (D_SCR0, D_SCR1)
                };
                Arm64Asm::new(&mut self.buf).fcmp_d(lhs, rhs);
                (op, true)
            }
            HirOp::IndexRemCmp {
                idx,
                divisor,
                op,
                rhs,
            } => {
                let value = self.gp_operand(idx, X_SCR0);
                let mut a = Arm64Asm::new(&mut self.buf);
                a.mov_imm64(X_SCR1, u64::from(divisor));
                a.udiv_w(X_SCR2, value, X_SCR1);
                a.msub_w(X_SCR0, X_SCR2, X_SCR1, value);
                a.cmp_w_imm(X_SCR0, rhs);
                (op, false)
            }
            HirOp::I32Cmp { op, a, b } => {
                let left = self.gp_operand(a, X_SCR0);
                let right = self.gp_operand(b, X_SCR1);
                Arm64Asm::new(&mut self.buf).cmp_w(left, right);
                (op, false)
            }
            _ => unreachable!(),
        };
        conditions(op, float)
    }

    pub(super) fn numeric_compare(&mut self, inst: &HirInst) {
        let (yes, _) = self.numeric_flags(inst, false);
        Arm64Asm::new(&mut self.buf).cset_w(X_SCR0, yes);
        self.store_gp(inst.val, X_SCR0);
    }

    fn no_copies(&self, to: usize, args: &[ValId]) -> bool {
        self.hir.blocks[to].params.iter().zip(args).all(|(p, arg)| {
            let dest = self.lir.val_loc[p.0 as usize];
            dest == Loc::None || dest == self.lir.val_loc[arg.0 as usize]
        })
    }

    // @ref LLP 0037.000#23 — branch directly to a copy-free cold
    // successor. The hot path still performs its parallel assignment.
    // Leave both original edge sequences intact if either owes fuel.
    fn hot_edge(&mut self, bi: usize, next: usize, flags: Option<(ArmCond, ArmCond)>) -> bool {
        if !weighted_edges() { return false; }
        let Terminator::Branch {
            cond, then_bb, else_bb, then_args, else_args,
            then_backedge: false, else_backedge: false,
        } = &self.hir.blocks[bi].term else { return false };
        let (left, right) = (then_bb.0 as usize, else_bb.0 as usize);
        let (cold, copies, hot) = if left == next {
            (right, else_args, then_args)
        } else if right == next {
            (left, then_args, else_args)
        } else { return false };
        if !self.no_copies(cold, copies) { return false; }
        let label = self.bb_labels[cold];
        if let Some((yes, no)) = flags {
            Arm64Asm::new(&mut self.buf).b_cond(if left == next { no } else { yes }, label);
        } else {
            let reg = self.gp_operand(*cond, X_SCR0);
            let mut a = Arm64Asm::new(&mut self.buf);
            if left == next { a.cbz_w(reg, label); } else { a.cbnz_w(reg, label); }
        }
        self.emit_edge_moves(next, hot);
        true
    }

    // If either edge has work, return the label for the ordinary false
    // path. In particular, the taken edge must still charge backedge fuel.
    pub(super) fn branch_false(&mut self, bi: usize, cond: ValId, next: usize, profiled: bool) -> Option<Label> {
        if self.branch_only.get(cond.0 as usize) != Some(&true) {
            if self.select_join(bi, next, None) { return None; }
            if profiled && self.hot_edge(bi, next, None) { return None; }
            if profiled && let Terminator::Branch {
                then_bb, then_args, else_bb, else_args,
                then_backedge: false, else_backedge: false, ..
            } = &self.hir.blocks[bi].term
                && then_args.is_empty() && else_args.is_empty()
                && (then_bb.0 as usize == next || else_bb.0 as usize == next)
            {
                let reg = self.gp_operand(cond, X_SCR0);
                let mut a = Arm64Asm::new(&mut self.buf);
                if then_bb.0 as usize == next {
                    a.cbz_w(reg, self.bb_labels[else_bb.0 as usize]);
                } else {
                    a.cbnz_w(reg, self.bb_labels[then_bb.0 as usize]);
                }
                return None;
            }
            let target = self.buf.new_label();
            self.load_gp(X_SCR0, cond);
            Arm64Asm::new(&mut self.buf).cbz_w(X_SCR0, target);
            return Some(target);
        }
        let inst = self.hir.inst(cond);
        let (yes, no) = match inst.op {
            HirOp::TaggedStrictEq { a, b } | HirOp::TaggedStrictNeq { a, b } => {
                self.load_gp(1, a);
                self.load_gp(2, b);
                assert!(self.eq_flags(a, b));
                if matches!(inst.op, HirOp::TaggedStrictEq { .. }) {
                    (ArmCond::Eq, ArmCond::Ne)
                } else {
                    (ArmCond::Ne, ArmCond::Eq)
                }
            }
            _ => self.numeric_flags(inst, true),
        };
        if self.select_join(bi, next, Some(yes)) { return None; }
        if profiled && self.hot_edge(bi, next, Some((yes, no))) { return None; }
        if let Terminator::Branch {
            then_bb,
            then_args,
            then_backedge: false,
            else_bb,
            else_args,
            else_backedge: false,
            ..
        } = &self.hir.blocks[bi].term
        {
            let left = then_bb.0 as usize;
            let right = else_bb.0 as usize;
            if self.no_copies(left, then_args) && self.no_copies(right, else_args) {
                let mut a = Arm64Asm::new(&mut self.buf);
                if left == next {
                    a.b_cond(no, self.bb_labels[right]);
                } else {
                    a.b_cond(yes, self.bb_labels[left]);
                    if right != next {
                        a.b(self.bb_labels[right]);
                    }
                }
                return None;
            }
        }
        let target = self.buf.new_label();
        Arm64Asm::new(&mut self.buf).b_cond(no, target);
        Some(target)
    }

    // @ref LLP 0032.003#2.1 — coercion resumes at the comparison after the read.
    #[cfg(all(unix, feature = "jit", target_arch = "aarch64"))]
    pub(super) fn object_eq(&mut self, dst: ValId, lhs: ValId, rhs: ValId, neq: bool, deopt: u32) {
        #[cfg(all(test, target_os = "macos"))]
        if self.hir.repeated_methods {
            REPEATED.set(true);
        }
        let miss = self.alloc_deopt_stub(deopt);
        let compare = self.buf.new_label();
        self.load_gp(X_SCR0, lhs);
        self.load_gp(X_SCR1, rhs);
        let mut a = Arm64Asm::new(&mut self.buf);
        const { assert!(VAL_PTAG_MASK == 0xffff << 48) }
        a.mov_imm64(X_SCR3, VAL_PTAG_OBJECT >> 48);
        a.lsr_x_imm(X_SCR2, X_SCR0, 48);
        a.cmp_w(X_SCR2, X_SCR3);
        a.b_cond(ArmCond::Ne, miss);
        a.lsr_x_imm(X_SCR2, X_SCR1, 48);
        a.cmp_w(X_SCR2, X_SCR3);
        a.b_cond(ArmCond::Eq, compare);
        a.mov_imm64(X_SCR2, VAL_ETAG_NULL);
        a.cmp_x(X_SCR1, X_SCR2);
        a.b_cond(ArmCond::Eq, compare);
        a.mov_imm64(X_SCR2, VAL_ETAG_UNDEFINED);
        a.cmp_x(X_SCR1, X_SCR2);
        a.b_cond(ArmCond::Ne, miss);
        a.buf.bind(compare);
        a.cmp_x(X_SCR0, X_SCR1);
        a.cset_w(X_SCR0, if neq { ArmCond::Ne } else { ArmCond::Eq });
        self.store_gp(dst, X_SCR0);
    }

    // @ref LLP 0037.000#16 — AOT uses the same proof from live values and
    // their producers. Both operands stay in x1 and x2 until the helper call.
    fn eq_flags(&mut self, lhs: ValId, rhs: ValId) -> bool {
        #[cfg(not(all(unix, feature = "jit", target_arch = "aarch64")))]
        if !enabled() {
            return false;
        }
        let ops = [&self.hir.inst(lhs).op, &self.hir.inst(rhs).op];
        let mut a = Arm64Asm::new(&mut self.buf);
        if ops.iter().any(|op| {
            matches!(
                op,
                HirOp::BoxBool(_)
                    | HirOp::ConstTagged(
                        VAL_ETAG_NULL
                            | VAL_ETAG_UNDEFINED
                            | VAL_ETAG_EMPTY
                            | VAL_ETAG_FALSE
                            | VAL_ETAG_TRUE
                    )
            )
        }) {
            a.cmp_x(1, 2);
            #[cfg(test)]
            EQ_EMITTED.set(EQ_EMITTED.get() | 1);
        } else if ops.iter().any(|op| matches!(op, HirOp::BoxF64(_))) {
            compare_numbers(&mut a);
            #[cfg(test)]
            EQ_EMITTED.set(EQ_EMITTED.get() | 2);
        } else if enabled() {
            // A raw match alone would equate NaNs and miss opposite signed zeros.
            let number = a.buf.new_label();
            let done = a.buf.new_label();
            a.mov_imm64(X_SCR0, VAL_FIRST_TAG_BITS);
            a.cmp_x(1, X_SCR0);
            a.b_cond(ArmCond::Cc, number);
            a.cmp_x(1, 2);
            a.b_cond(ArmCond::Eq, done);
            string_or_bigint(&mut a);
            a.b_cond(ArmCond::Ne, done);
            // @ref LLP 0001#3.3 — all strings have a UTF-16 length in the
            // header. Equal lengths and BigInts still need a content check.
            #[cfg(all(unix, feature = "jit", target_arch = "aarch64"))]
            if self.iterators {
                let slow = a.buf.new_label();
                a.cmp_pointer_tag(1, X_SCR0, VAL_PTAG_STRING);
                a.b_cond(ArmCond::Ne, slow);
                a.cmp_pointer_tag(2, X_SCR1, VAL_PTAG_STRING);
                a.b_cond(ArmCond::Ne, done);
                a.add_x_uxtw(X_SCR0, X_CAGE, 1);
                a.add_x_uxtw(X_SCR1, X_CAGE, 2);
                a.ldr_w(X_SCR0, X_SCR0, 4);
                a.ldr_w(X_SCR1, X_SCR1, 4);
                a.cmp_w(X_SCR0, X_SCR1);
                a.b_cond(ArmCond::Ne, done);
                a.buf.bind(slow);
            }
            a.mov_x(0, X_VM);
            self.emit_call_helper(JitHelperId::SlowStrictEq);
            let mut a = Arm64Asm::new(&mut self.buf);
            a.cmp_w_imm(0, 1);
            a.b(done);
            a.buf.bind(number);
            compare_numbers(&mut a);
            a.buf.bind(done);
        } else {
            return false;
        }
        true
    }

    pub(super) fn direct_eq(&mut self, lhs: ValId, rhs: ValId, negate: bool) -> bool {
        if !self.eq_flags(lhs, rhs) {
            return false;
        }
        let mut a = Arm64Asm::new(&mut self.buf);
        a.cset_w(0, if negate { ArmCond::Ne } else { ArmCond::Eq });
        true
    }

    #[cfg(all(unix, feature = "jit", target_arch = "aarch64"))]
    pub(super) fn direct_truth(&mut self) -> bool {
        if !enabled() {
            return false;
        }
        // Excluding numbers, strings and BigInts leaves Empty, undefined,
        // null and false on one side of the tag boundary, all truthy values above.
        const {
            assert!(VAL_FIRST_TAG_BITS == VAL_ETAG_EMPTY);
            assert!(VAL_ETAG_EMPTY < VAL_ETAG_UNDEFINED && VAL_ETAG_UNDEFINED < VAL_ETAG_NULL);
            assert!(VAL_ETAG_NULL < VAL_ETAG_FALSE && VAL_ETAG_FALSE < VAL_ETAG_TRUE);
            assert!(VAL_ETAG_TRUE < VAL_ETAG_SYMBOL && VAL_ETAG_TRUE < VAL_PTAG_OBJECT);
        }
        let mut a = Arm64Asm::new(&mut self.buf);
        let slow = a.buf.new_label();
        let done = a.buf.new_label();
        a.mov_imm64(X_SCR0, VAL_FIRST_TAG_BITS);
        a.cmp_x(1, X_SCR0);
        a.b_cond(ArmCond::Cc, slow);
        string_or_bigint(&mut a);
        a.b_cond(ArmCond::Eq, slow);
        a.mov_imm64(X_SCR0, VAL_ETAG_FALSE);
        a.cmp_x(1, X_SCR0);
        a.cset_w(0, ArmCond::Hi);
        a.buf.bind(done);
        a.buf.set_section(Section::Far);
        a.buf.bind(slow);
        a.mov_x(0, X_VM);
        self.emit_call_helper(JitHelperId::SlowToBool);
        Arm64Asm::new(&mut self.buf).b(done);
        self.buf.set_section(Section::Hot);
        true
    }
}

// With one known number FCMP also rejects every tag, since each is a NaN.
fn compare_numbers(a: &mut Arm64Asm<'_>) {
    a.fmov_d_x(D_SCR0, 1);
    a.fmov_d_x(D_SCR1, 2);
    a.fcmp_d(D_SCR0, D_SCR1);
}

#[cfg(all(test, not(feature = "jit")))]
#[test]
fn ordered_and_unordered_branches_allow_either_edge_to_fall_through() {
    use crate::hir::ValueType;
    use crate::lir::{NUM_ALLOC_FP_ARM64, allocate_registers_for_target};
    if std::env::var_os("IBEX_AOT_NO_ARM_BRANCH_FUSION").is_some() {
        return;
    }
    for op in [
        CmpOp::Lt,
        CmpOp::Le,
        CmpOp::Gt,
        CmpOp::Ge,
        CmpOp::Eq,
        CmpOp::Neq,
    ] {
        for then_first in [false, true] {
            let mut hir = HirFunction::new(0, 2, 0);
            let bb = hir.new_block(0);
            let first = hir.new_block(1);
            let second = hir.new_block(2);
            let (then_bb, else_bb) = if then_first {
                (first, second)
            } else {
                (second, first)
            };
            let a = hir.emit(
                bb,
                0,
                ValueType::UNBOXED_F64,
                HirOp::ConstF64(f64::NAN.to_bits()),
            );
            let b = hir.emit(bb, 0, ValueType::UNBOXED_F64, HirOp::ConstF64(0));
            let cond = hir.emit(bb, 0, ValueType::UNBOXED_BOOL, HirOp::F64Cmp { op, a, b });
            hir.blocks[0].term = Terminator::Branch {
                cond,
                then_bb,
                else_bb,
                then_args: vec![],
                else_args: vec![],
                then_backedge: false,
                else_backedge: false,
            };
            hir.blocks[then_bb.0 as usize].term = Terminator::Return(a);
            hir.blocks[else_bb.0 as usize].term = Terminator::Return(b);
            let lir = allocate_registers_for_target(&hir, false, NUM_ALLOC_FP_ARM64);
            let code = emit_aarch64(&hir, &lir, false).unwrap();
            let mut words = code.bytes[..code.hot_len]
                .as_chunks::<4>()
                .0
                .iter()
                .copied()
                .map(u32::from_le_bytes);
            words
                .find(|w| w & 0xffe0_fc1f == 0x1e60_2000)
                .expect("FCMP");
            let branch = words.next().unwrap();
            assert_eq!(branch & 0xff00_0010, 0x5400_0000); // B.cond directly after FCMP
            assert_ne!(words.next().unwrap() >> 26, 0b000101); // no trampoline
            // FCMP produces these NZCV flags for <, =, > and unordered (NaN).
            for (flags, expect) in [
                (0b1000, -1.0f64),
                (0b0110, -0.0),
                (0b0010, 1.0),
                (0b0011, f64::NAN),
            ] {
                let n = flags & 8 != 0;
                let z = flags & 4 != 0;
                let c = flags & 2 != 0;
                let v = flags & 1 != 0;
                let taken = match branch & 15 {
                    0 => z,
                    1 => !z,
                    2 => c,
                    3 => !c,
                    8 => c && !z,
                    9 => !c || z,
                    10 => n == v,
                    11 => n != v,
                    12 => !z && n == v,
                    13 => z || n != v,
                    _ => unreachable!(),
                };
                let result = match op {
                    CmpOp::Lt => expect < 0.0,
                    CmpOp::Le => expect <= 0.0,
                    CmpOp::Gt => expect > 0.0,
                    CmpOp::Ge => expect >= 0.0,
                    CmpOp::Eq => expect == 0.0,
                    CmpOp::Neq => expect != 0.0,
                };
                assert_eq!(taken != then_first, result, "{op:?} {expect}");
            }
        }
    }
}

#[cfg(all(test, not(feature = "jit")))]
#[test]
fn comparison_stays_materialized_for_snapshots_edges_and_later_users() {
    use crate::hir::{DeoptState, ValueType};
    let mut hir = HirFunction::new(0, 2, 0);
    let bb = hir.new_block(0);
    let yes = hir.new_block(2);
    let no = hir.new_block(4);
    let a = hir.emit(bb, 0, ValueType::ANY_TAGGED, HirOp::EntryReg(0));
    let b = hir.emit(bb, 0, ValueType::ANY_TAGGED, HirOp::EntryReg(1));
    let cond = hir.emit(
        bb,
        0,
        ValueType::UNBOXED_BOOL,
        HirOp::TaggedStrictEq { a, b },
    );
    hir.blocks[0].term = Terminator::Branch {
        cond,
        then_bb: yes,
        else_bb: no,
        then_args: vec![],
        else_args: vec![],
        then_backedge: false,
        else_backedge: false,
    };
    hir.blocks[1].term = Terminator::Return(a);
    hir.blocks[2].term = Terminator::Return(b);
    let selected = |h: &HirFunction| branch_only(h).get(cond.0 as usize) == Some(&true);
    let active = enabled() && std::env::var_os("IBEX_AOT_NO_ARM_BRANCH_FUSION").is_none();
    assert_eq!(selected(&hir), active);
    hir.deopts.push(DeoptState {
        bc_pc: 1,
        reg_map: vec![(0, cond)],
    });
    assert!(!selected(&hir));
    hir.deopts.clear();
    let term = hir.blocks[0].term.clone();
    if let Terminator::Branch { then_args, .. } = &mut hir.blocks[0].term {
        then_args.push(cond);
    }
    assert!(!selected(&hir));
    hir.blocks[0].term = term;
    hir.emit(bb, 1, ValueType::ANY_TAGGED, HirOp::EntryReg(0));
    assert!(!selected(&hir));
    hir.insts.last_mut().unwrap().dead = true;
    assert_eq!(selected(&hir), active);
    hir.emit(yes, 2, ValueType::ANY_TAGGED, HirOp::BoxBool(cond));
    assert!(!selected(&hir));
}

#[cfg(all(test, not(feature = "jit")))]
#[test]
fn aot_strict_equality_reserves_content_checks_for_unknown_operands() {
    use crate::{
        CompileConfig, build::BuildConfig, compile_function_detailed, snapshot::FeedbackSnapshot,
    };
    let bc = ibex_compile::compile_source(
        "function test(x,y,z) { if(x===null) return true; if(x!==1) return y===z; return false; }",
        &ibex_compile::CompileOptions {
            is_script: true,
            ..Default::default()
        },
    )
    .unwrap();
    let view = ibex_bc::verify_module_header(&bc).unwrap();
    let cfg = CompileConfig {
        target: TargetArch::Aarch64,
        build: BuildConfig {
            skip_profitability: true,
            ..Default::default()
        },
        verify_always: true,
        ..Default::default()
    };
    EQ_EMITTED.set(0);
    let (_, _, code) =
        compile_function_detailed(&view, 1, &FeedbackSnapshot::default(), cfg).unwrap();
    let count = |emit: fn(&mut Arm64Asm<'_>)| {
        let mut buf = CodeBuf::new();
        emit(&mut Arm64Asm::new(&mut buf));
        code.bytes
            .windows(buf.hot.len())
            .step_by(4)
            .filter(|w| *w == buf.hot)
            .count()
    };
    let calls = count(|a| {
        a.ldr_x(X_TMP, X_TMP, JitHelperId::SlowStrictEq as u32 * 8);
        a.blr(X_TMP);
    });
    assert_eq!(EQ_EMITTED.get(), if enabled() { 3 } else { 0 });
    assert_eq!(count(compare_numbers), if enabled() { 2 } else { 0 });
    assert_eq!(count(string_or_bigint), usize::from(enabled()));
    assert_eq!(calls, if enabled() { 1 } else { 3 });
}

#[cfg(all(test, target_os = "macos", feature = "jit", target_arch = "aarch64"))]
#[test]
fn comparing_cold_fields_preserves_left_to_right_effects() {
    use super::packed::tests::run;
    let src = r#"
      function Link(key,tail){this.key=key;this.tail=tail;}
      var calls=0, reads=0;
      function same(x,y){calls++;return x===y;}
      function match(a,b){
        if(!(a instanceof Link)) return same(a,b);
        if(!(b instanceof Link)) return false;
        while(a!==null && b!==null){
          if(!same(a.key,b.key)) return false;
          a=a.tail; b=b.tail;
        }
        return a===b;
      }
      var x=new Link(1,new Link(2,null)),y=new Link(1,new Link(2,null));
      for(var i=0;i<32;i++) print(match(x,i),match(i,i),calls);
      for(var j=0;j<32;j++) print(match(x,y),calls);
      Object.defineProperty(x,"key",{get:function(){++reads;return 1;}});
      Object.defineProperty(y,"key",{get:function(){throw reads;}});
      try{match(x,y);}catch(e){print(e,reads,calls);}
    "#;
    for step in [1, 13, 19, 67, u64::MAX] {
        assert_eq!(run(src, step, false), run(src, step, true), "step {step}");
    }
}

#[cfg(all(test, feature = "jit", target_arch = "aarch64", target_os = "macos"))]
thread_local! {
    static REPEATED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

#[cfg(all(feature = "jit", target_arch = "aarch64", target_os = "macos"))]
#[test]
fn guarded_readers_compare_updated_fields_once() {
    use super::packed::tests::run;

    let src = r#"
        var config={active:{}}, calls=0, coercions=0;
        function Job() { this.key=config.active; this.value=0 }
        Job.prototype.start=function(n){ calls++; this.value=n };
        Job.prototype.ready=function(){ return this.value % 2 };
        Job.prototype.adjust=function(n){ calls++; this.value=n+1 };
        Job.prototype.read=function(){ return this.value };
        Job.prototype.run=function(n){
            this.start(n);
            if (!this.ready()) return this.key==config.active;
            this.adjust(n);
            return this.read();
        };
        var job=new Job(), sum=0;
        for(var i=0;i<60;i++) sum+=job.run(i);
        job.key={};
        print(sum,job.run(20),calls);
        config.active={valueOf(){coercions++;return 7}};
        job.key=7;
        print(job.run(22),coercions,calls);
        Job.prototype.adjust=function(n){ calls++; this.value=n-1 };
        print(job.run(23),coercions,calls);
    "#;
    REPEATED.set(false);
    for step in [7, 19, u64::MAX] {
        let expected = run(src, step, false);
        assert!(expected.0.contains("true 1 92"), "{expected:?}");
        assert_eq!(run(src, step, true), expected, "step {step}");
    }
    if std::env::var_os("IBEX_JIT_NO_REPEATED_METHOD").is_none()
        && std::env::var_os("IBEX_GC_STRESS").is_none()
    {
        assert!(REPEATED.get());
    }
}

// @ref LLP 0037.000#23 — isNameContinue's two edges converge on
// the same block. Its count includes every visit to the private arm.
#[test]
fn a_join_does_not_own_all_of_its_visits() {
    assert_eq!(edge_weights(422726, [334777, 422726], [true, false]), [334777, 87949]);
    assert_eq!(edge_weights(422726, [422726, 334777], [false, true]), [87949, 334777]);
    assert_eq!(edge_weights(20, [3, 7], [true, true]), [3, 7]);
    assert_eq!(edge_weights(20, [3, 7], [false, false]), [0, 0]);
    assert_eq!(edge_weights(20, [u64::MAX, 19], [true, false]), [20, 0]);
    assert_eq!(edge_weights(20, [3, 7], [true, false]), [3, 7]);
}

#[test]
fn the_same_marginal_counts_can_have_different_order() {
    let trace = |changes| BranchFlow { hits: [17024, 16035], changes };
    assert!(!trace(1).mixed());
    assert!(trace(12864).mixed());
    assert!(trace(16565).mixed());
    assert!(!BranchFlow { hits: [200, 200], changes: 200 }.mixed());
    assert!(!BranchFlow { hits: [100, 900], changes: 180 }.mixed());
}

#[cfg(all(test, not(feature = "jit")))]
#[test]
fn select_requires_a_single_result_and_effect_free_arms() {
    use crate::{CompileConfig, build::BuildConfig, compile_function_detailed, snapshot::FeedbackSnapshot};
    use ibex_compile::{CompileOptions, compile_source};

    let check = |src: &str, accepted: bool, float: bool| {
        let bytes = compile_source(src, &CompileOptions {
            is_script: true, ..Default::default()
        }).unwrap();
        let view = ibex_bc::verify_module_header(&bytes).unwrap();
        let compile = |count_blocks| compile_function_detailed(
            &view, 1, &FeedbackSnapshot::default(), CompileConfig {
                target: TargetArch::Aarch64, count_blocks, verify_always: true,
                build: BuildConfig { skip_profitability: true, ..Default::default() },
                ..Default::default()
            },
        ).unwrap();
        let (h, lir, code) = compile(false);
        let picks: Vec<_> = (0..h.blocks.len()).filter_map(|i| Choices::pick(&h, &lir, i)).collect();
        assert_eq!(picks.len(), usize::from(accepted), "{src}");
        if !accepted { return; }
        let arms = picks[0];
        let enabled = std::env::var("IBEX_AOT_ARM_SELECT").as_deref() == Ok("1");
        let opcode = if float { 0x1e60_0c00 } else { 0x9a80_0000 };
        let selects = |code: &CompiledCode| code.bytes[..code.hot_len].as_chunks::<4>().0.iter()
            .any(|&w| u32::from_le_bytes(w) & 0xffe0_0c00 == opcode);
        assert_eq!(selects(&code), enabled, "{src}");
        let (_, _, counted) = compile(true);
        assert_eq!(counted.block_calls().len(), h.blocks.len());
        assert!(!selects(&counted));
        let mut biased = vec![4096; h.blocks.len()];
        for i in arms.iter().filter_map(|arm| arm.via) {
            assert_eq!(code.block_ranges()[i].is_empty(), enabled);
            assert!(!counted.block_ranges()[i].is_empty());
            biased[i] = 1;
        }
        let cold = emit_with_visits(&h, &lir, false, &biased).unwrap();
        assert!(!selects(&cold));
    };
    check("function f(x,a,b){return x?a:b}", true, false);
    check("function f(x,a,b){if(x)b=a;return b}", true, false);
    check("function f(t){let n=0;for(let i=0;i<t.length;i++){if(t[i]===0)n++}return n}", true, true);
    for src in [
        "function f(x,a,b){return x?a.x:b}",
        "function f(x,a,b){return x?a():b}",
        "function f(x,a,b){return x?(a.x=b):b}",
        "function f(x,a,b){return x?a+1:b}",
        "function f(x,a,b){return x?[a]:b}",
        "function f(x,a,b){if(x){a=b;b=x}return a===b}",
    ] {
        check(src, false, false);
    }
}
