//! @ref LLP 0037.000#19 — separate the value needed by the VM from where it lives.
//! Keep the restart PC and bytecode register in the original map. Only pure,
//! non-allocating reconstruction is admitted by this first lowering.
use crate::{
    hir::{HirFunction, HirOp, Repr, Terminator, ValId},
    lir::{LirFunction, Loc},
    rules::inst_deopt_id,
};

/// One use of a snapshot. An earlier guard and a later call may share a map
/// without sharing a continuation. These are potential sites, not counters.
#[derive(Debug)]
pub struct Exit {
    pub block: u32,
    pub pc: u32,
    pub map: u32,
    pub kind: &'static str,
    pub after_call: Option<u32>,
    pub destination: Option<u8>,
    pub recipes: Vec<(u8, &'static str)>,
}

pub fn analyze(hir: &HirFunction, lir: &LirFunction) -> Vec<Exit> {
    let mut sites = Vec::new();
    for block in &hir.blocks {
        let mut record = |pc, map: u32, kind, after_call, destination| {
            let recipes = hir.deopts[map as usize]
                .reg_map
                .iter()
                .map(|&(r, v)| {
                    let source = match (hir.val_ty(v).repr, lir.val_loc[v.0 as usize]) {
                        _ if lir.recovery.bits(v).is_some() => "immediate",
                        (_, Loc::RematUpval(_)) => "upvalue",
                        (_, Loc::RootSlot(_)) => "root",
                        (_, Loc::None) => "unavailable",
                        (Repr::F64, _) => "box-f64",
                        (Repr::I32, _) => "box-i32",
                        (Repr::Bool, _) => "box-bool",
                        (Repr::Tagged, _) => "tagged",
                        _ => "unavailable",
                    };
                    (r, source)
                })
                .collect();
            sites.push(Exit {
                block: block.id.0,
                pc,
                map,
                kind,
                after_call,
                destination,
                recipes,
            });
        };
        for id in &block.insts {
            let i = &hir.insts[id.0 as usize];
            if i.dead {
                continue;
            }
            let Some(map) = inst_deopt_id(&i.op) else {
                continue;
            };
            match i.op {
                HirOp::Call {
                    post_pc,
                    dst_bc_reg,
                    ..
                }
                | HirOp::CallProp {
                    post_pc,
                    dst_bc_reg,
                    ..
                } => record(i.bc_pc, map, "call", Some(post_pc), Some(dst_bc_reg)),
                HirOp::Construct {
                    post_pc,
                    dst_bc_reg,
                    ..
                } => record(i.bc_pc, map, "construct", Some(post_pc), Some(dst_bc_reg)),
                HirOp::ChargeCallFuel { .. } => record(i.bc_pc, map, "entry-charge", None, None),
                HirOp::FuelCheck { .. } => record(i.bc_pc, map, "fuel", None, None),
                HirOp::Deopt { .. } => record(i.bc_pc, map, "cold", None, None),
                _ => record(i.bc_pc, map, "retry", None, None),
            }
        }
        if let Terminator::Deopt { deopt } = block.term {
            record(
                hir.deopts[deopt as usize].bc_pc,
                deopt,
                "cold-edge",
                None,
                None,
            );
        }
    }
    sites
}

// Include BOTH arms, all block arguments and values crossing a helper. Fuel
// checks synthesized on incoming edges consume these even for a dead phi.
fn ordinary_uses(hir: &HirFunction) -> Vec<bool> {
    let mut used = vec![false; hir.val_to_inst.len()];
    let mut mark = |v: ValId| used[v.0 as usize] = true;
    for i in hir.insts.iter().filter(|i| !i.dead) {
        i.op.for_each_use(&mut mark);
    }
    for b in &hir.blocks {
        match &b.term {
            Terminator::Return(v) => mark(*v),
            Terminator::Jump { args, .. } => args.iter().copied().for_each(&mut mark),
            Terminator::Branch {
                cond,
                then_args,
                else_args,
                ..
            } => {
                mark(*cond);
                then_args
                    .iter()
                    .chain(else_args)
                    .copied()
                    .for_each(&mut mark);
            }
            Terminator::Deopt { .. } => {}
        }
    }
    used
}

// The emitter already knows how to box raw numbers and booleans when
// restoring a frame. Move that work to the exit before computing liveness.
// Never drop a normal use or treat an unsigned word as signed.
#[cfg(not(feature = "jit"))]
pub(crate) fn defer_boxes(hir: &mut HirFunction) {
    if hir.deopts.is_empty() {
        return;
    }
    let uses = ordinary_uses(hir);
    let mut deferred = Vec::new();
    for map in &mut hir.deopts {
        for (_, v) in &mut map.reg_map {
            if uses[v.0 as usize] {
                continue;
            }
            let id = hir.val_to_inst[v.0 as usize];
            let inst = &hir.insts[id.0 as usize];
            if inst.dead {
                continue;
            }
            let (raw, repr) = match inst.op {
                HirOp::BoxF64(v) => (v, Repr::F64),
                HirOp::BoxBool(v) => (v, Repr::Bool),
                _ => continue,
            };
            let source = &hir.insts[hir.val_to_inst[raw.0 as usize].0 as usize];
            if !source.dead && source.ty.repr == repr {
                *v = raw;
                deferred.push(id);
            }
        }
    }
    if !deferred.is_empty() {
        for id in deferred {
            hir.insts[id.0 as usize].dead = true;
        }
        for block in &mut hir.blocks {
            block.insts.retain(|id| !hir.insts[id.0 as usize].dead);
        }
    }
}

/// Cold-only constants need no register or root. Keep the logical SSA value in
/// each snapshot for verification and diagnostics, independently of its location.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Plan(Vec<(ValId, u64)>);

impl Plan {
    pub(crate) fn build(hir: &HirFunction) -> Self {
        use crate::abi::{
            VAL_CANONICAL_NAN, VAL_ETAG_FALSE, VAL_ETAG_NULL, VAL_ETAG_TRUE, VAL_ETAG_UNDEFINED,
            VAL_FIRST_TAG_BITS,
        };
        if hir.deopts.is_empty() {
            return Self::default();
        }
        let uses = ordinary_uses(hir);
        let mut constants = Vec::new();
        for i in &hir.insts {
            if i.dead || uses[i.val.0 as usize] || i.ty.may_be_gc_ptr() {
                continue;
            }
            let bits = match (i.ty.repr, &i.op) {
                (Repr::F64, HirOp::ConstF64(x)) => {
                    if *x >= VAL_FIRST_TAG_BITS {
                        VAL_CANONICAL_NAN
                    } else {
                        *x
                    }
                }
                (Repr::I32, HirOp::ConstI32(x)) => f64::from(*x).to_bits(),
                (Repr::Bool, HirOp::ConstBool(x)) => VAL_ETAG_FALSE | u64::from(*x),
                (Repr::Tagged, HirOp::ConstTagged(x))
                    if *x < VAL_FIRST_TAG_BITS
                        || matches!(
                            *x,
                            VAL_ETAG_FALSE | VAL_ETAG_TRUE | VAL_ETAG_NULL | VAL_ETAG_UNDEFINED
                        ) =>
                {
                    *x
                }
                _ => continue,
            };
            constants.push((i.val, bits));
        }
        constants.sort_unstable_by_key(|&(v, _)| v);
        Self(constants)
    }

    #[inline]
    pub(crate) fn bits(&self, value: ValId) -> Option<u64> {
        self.0
            .binary_search_by_key(&value, |&(v, _)| v)
            .ok()
            .map(|k| self.0[k].1)
    }

    pub(crate) fn valid(&self, hir: &HirFunction, locations: &[Loc]) -> bool {
        self.0.is_empty()
            || (*self == Self::build(hir)
                && self
                    .0
                    .iter()
                    .all(|(v, _)| locations.get(v.0 as usize) == Some(&Loc::None)))
    }
}

#[cfg(all(test, not(feature = "jit")))]
mod tests {
    use super::*;
    use crate::hir::{DeoptState, ValueType as Ty};
    use crate::lir::{NUM_ALLOC_FP_ARM64, allocate_with_recovery};

    #[test]
    fn retry_and_child_pause_preserve_aliases_and_skip_the_child_result() {
        let mut h = HirFunction::new(0, 6, 0);
        let b = h.new_block(0);
        let call = h.emit(b, 0, Ty::ANY_TAGGED, HirOp::EntryReg(0));
        let n = h.emit(b, 0, Ty::UNBOXED_F64, HirOp::ConstF64((-0.0f64).to_bits()));
        let t = h.emit(b, 0, Ty::UNBOXED_BOOL, HirOp::ConstBool(true));
        let x = h.emit(b, 0, Ty::TAGGED_NUMBER, HirOp::BoxF64(n));
        let y = h.emit(b, 0, Ty::TAGGED_BOOL, HirOp::BoxBool(t));
        let z = h.emit(b, 0, Ty::TAGGED_NUMBER, HirOp::BoxF64(n));
        let map = h.add_deopt(DeoptState {
            bc_pc: 3,
            reg_map: vec![(0, call), (1, x), (2, y), (3, y), (4, z)],
        });
        let out = h.emit(
            b,
            3,
            Ty::ANY_TAGGED,
            HirOp::Call {
                callee: call,
                this_val: call,
                args: vec![z],
                dst_bc_reg: 3,
                bc_pc: 3,
                post_pc: 7,
                deopt: map,
            },
        );
        h.blocks[0].term = Terminator::Return(out);
        defer_boxes(&mut h);
        assert!(h.inst(x).dead && h.inst(y).dead && !h.inst(z).dead);
        assert_eq!(
            h.deopts[map as usize].reg_map,
            [(0, call), (1, n), (2, t), (3, t), (4, z)]
        );
        let plan = Plan::build(&h);
        assert_eq!(plan.bits(n), None); // also used by a live box
        assert_eq!(plan.bits(t), Some(crate::abi::VAL_ETAG_TRUE));
        let lir = allocate_with_recovery(&h, false, NUM_ALLOC_FP_ARM64, plan);
        crate::check::check_hir(&h).unwrap();
        crate::check::check_lir(&h, &lir).unwrap();
        assert_eq!(lir.val_loc[t.0 as usize], Loc::None);
        let entries = analyze(&h, &lir);
        assert_eq!(entries.len(), 1);
        let e = &entries[0];
        assert_eq!(
            (e.pc, e.map, e.after_call, e.destination),
            (3, map, Some(7), Some(3))
        );
        assert_eq!(e.recipes[2], (2, "immediate"));
        assert!(matches!(lir.val_loc[call.0 as usize], Loc::RootSlot(_)));
        crate::arch::aarch64::emit_aarch64(&h, &lir, false).unwrap();
        let mut broken = lir;
        broken.recovery.0[0].1 = 0;
        assert!(crate::check::check_lir(&h, &broken).is_err());
    }

    #[test]
    fn cold_values_keep_their_bits_and_a_new_edge_invalidates_a_recipe() {
        let mut h = HirFunction::new(0, 5, 0);
        let b = h.new_block(0);
        let minus = h.emit(b, 0, Ty::UNBOXED_F64, HirOp::ConstF64((-0.0f64).to_bits()));
        let nan = h.emit(b, 0, Ty::UNBOXED_F64, HirOp::ConstF64(u64::MAX));
        let word = h.emit(b, 0, Ty::UNBOXED_I32, HirOp::ConstI32(-4));
        let ptr = h.emit(b, 0, Ty::ANY_TAGGED, HirOp::EntryReg(0));
        let map = h.add_deopt(DeoptState {
            bc_pc: 3,
            reg_map: vec![(0, minus), (1, nan), (2, word), (3, ptr)],
        });
        h.blocks[0].term = Terminator::Deopt { deopt: map };
        let plan = Plan::build(&h);
        assert_eq!(plan.bits(minus), Some((-0.0f64).to_bits()));
        assert_eq!(plan.bits(nan), Some(crate::abi::VAL_CANONICAL_NAN));
        assert_eq!(plan.bits(word), Some((-4.0f64).to_bits()));
        assert_eq!(plan.bits(ptr), None);
        let lir = allocate_with_recovery(&h, false, NUM_ALLOC_FP_ARM64, plan);
        crate::check::check_lir(&h, &lir).unwrap();
        let other = h.new_block(3);
        h.add_block_param(other, Ty::UNBOXED_F64);
        h.blocks[0].term = Terminator::Jump {
            target: other,
            args: vec![minus],
            is_backedge: false,
        };
        assert!(crate::check::check_lir(&h, &lir).is_err());
    }
}
