//! Straight-line ARM emission, with optional guarded runs between instructions.
use super::*;

impl Arm64Emitter<'_> {
    pub(super) fn emit_body(&mut self, bi: usize, ids: &[InstId]) -> Result<(), String> {
        #[cfg(not(feature = "jit"))]
        {
            if let Some(scan) = crate::regions::scan::select(self.hir, self.lir, bi) {
                self.scan(&scan);
            }
            self.emit_gathers(bi, ids)
        }
        #[cfg(feature = "jit")]
        {
            self.emit_range(bi, ids, 0..ids.len())
        }
    }

    pub(super) fn emit_range(
        &mut self,
        _bi: usize,
        inst_ids: &[InstId],
        range: std::ops::Range<usize>,
    ) -> Result<(), String> {
        #[cfg(all(feature = "jit", target_os = "macos", target_arch = "aarch64"))]
        let mut copy = None;
        #[cfg(all(feature = "jit", target_os = "macos", target_arch = "aarch64"))]
        let mut chain = None;
        for at in range {
            let iid = &inst_ids[at];
            let inst = self.hir.insts[iid.0 as usize].clone();
            if !inst.dead {
                #[cfg(not(all(unix, feature = "jit", target_arch = "aarch64")))]
                if matches!(inst.op, HirOp::AllocObjBuf { .. })
                    && self.aot_pair_return(_bi, &inst, &inst_ids[at + 1..])
                {
                    break;
                }
                if self.branch_only.get(inst.val.0 as usize) == Some(&true) {
                    continue;
                }
                if self.lir.recovery.bits(inst.val).is_some() {
                    continue;
                }
                #[cfg(all(feature = "jit", target_os = "macos", target_arch = "aarch64"))]
                if matches!(inst.op, HirOp::LoadObjSlot { .. }) {
                    copy = self.try_copy_field(&inst, &inst_ids[at + 1..]);
                }
                #[cfg(all(feature = "jit", target_os = "macos", target_arch = "aarch64"))]
                if chain.is_none() && matches!(inst.op, HirOp::LoadObjOverflowSlot { .. }) {
                    chain = self.try_counter(&inst_ids[at..]);
                }
                #[cfg(all(feature = "jit", target_os = "macos", target_arch = "aarch64"))]
                if chain.is_none() && matches!(inst.op, HirOp::Call { .. }) {
                    chain = self.try_record_updates(*iid, &inst, &inst_ids[at + 1..]);
                }
                self.emit_inst(&inst, &inst_ids[..at], &inst_ids[at + 1..])?;
                #[cfg(all(feature = "jit", target_os = "macos", target_arch = "aarch64"))]
                if let Some((end, done)) = chain && *iid == end {
                    self.buf.bind(done);
                    self.last_store = None;
                    chain = None;
                }
                #[cfg(all(feature = "jit", target_os = "macos", target_arch = "aarch64"))]
                if let Some((store, done)) = copy && store == *iid {
                    self.buf.bind(done);
                    copy = None;
                }
                #[cfg(all(feature = "jit", target_os = "macos", target_arch = "aarch64"))]
                if matches!(inst.op, HirOp::CallProp { .. } | HirOp::Call { .. }) { self.try_cursor(_bi, at + 1, inst.val); }
            }
        }
        Ok(())
    }
}
