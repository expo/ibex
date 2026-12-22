//! @ref LLP 0037.000.000#3 — start with ordinary guest storage. A fast
//! operation either commits completely or leaves its inputs intact.
use super::*;

impl Lower<'_> {
    pub(super) fn operation(
        &mut self,
        view: &ModuleView<'_>,
        flow: &Flow<'_>,
        i: usize,
    ) -> Result<()> {
        use Op::*;
        let Inst { pc, op, .. } = flow.body().insts[i];
        match op {
            Ret(_) | RetUndef => {
                if let Ret(r) = op {
                    self.load(9, r);
                } else {
                    self.a.mov_imm64(9, VAL_ETAG_UNDEFINED);
                }
                self.a.str_x(9, X_OUT, 0);
                self.a.mov_w(0, X_ZR);
                self.a.b(self.done);
            }
            Mov { dst, src } => {
                self.load(9, src);
                self.store(dst, 9);
            }
            LoadZero(dst) => self.store(dst, X_ZR),
            LoadUndef(dst) => self.constant(dst, VAL_ETAG_UNDEFINED),
            LoadNull(dst) => self.constant(dst, VAL_ETAG_NULL),
            LoadTrue(dst) => self.constant(dst, VAL_ETAG_TRUE),
            LoadFalse(dst) => self.constant(dst, VAL_ETAG_FALSE),
            LoadI8 { dst, imm } => self.constant(dst, f64::from(imm).to_bits()),
            LoadI32 { dst, imm } => self.constant(dst, f64::from(imm).to_bits()),
            LoadConstF64 { dst, idx } => {
                let n = view.const_f64(idx).ok_or(reject(pc, "number constant"))?;
                self.constant(
                    dst,
                    if n.is_nan() {
                        VAL_CANONICAL_NAN
                    } else {
                        n.to_bits()
                    },
                );
            }
            LoadThis(dst) => {
                self.a.ldr_x(9, X_FP, FP_OFF_THIS_VAL as u32);
                self.store(dst, 9);
            }
            GetUpval { dst, idx } => self.capture(dst, idx),
            GetUpvals { dst, start, count } => {
                for j in 0..count {
                    self.capture(dst + j, start + j);
                }
            }
            LoadCell { dst, cell } => {
                self.load(9, cell);
                self.a.add_x_uxtw(10, X_CAGE, 9);
                self.a.ldr_w(9, 10, UPVAL_OFF_VALUE as u32);
                self.a.unpack_sv(None);
                self.store(dst, 9);
            }
            GetById { dst, obj, atom, ic } if self.mode.dynamic() => {
                let miss = self.retry(flow, i)?;
                self.probe_id(obj, atom, ic);
                let ready = self.a.buf.new_label();
                self.a.cmp_w_imm(0, 1);
                self.a.b_cond(ArmCond::Eq, ready);
                self.a.cmp_w_imm(0, 2);
                self.a.b_cond(ArmCond::Ne, miss);
                self.a.ldr_x(5, X_SP, RESULT);
                self.getter(flow, i, miss)?;
                let done = self.a.buf.new_label();
                self.a.b(done);
                self.a.buf.bind(ready);
                self.a.ldr_x(9, X_SP, RESULT);
                self.store(dst, 9);
                self.a.buf.bind(done);
            }
            GetById { dst, obj, atom, ic } => {
                let miss = self.retry(flow, i)?;
                if !self.forwarded(i, obj, miss) {
                    self.get_id(obj, atom, ic, miss);
                    self.a.ldr_x(9, X_SP, RESULT);
                }
                self.store(dst, 9);
            }
            PutById { obj, val, atom, ic } => {
                let miss = self.retry(flow, i)?;
                self.a.mov_x(0, X_VM);
                self.a.mov_x(1, X_CAGE);
                self.load(2, obj);
                self.load(3, val);
                self.a.mov_imm64(4, atom.into());
                self.pic(5, ic);
                self.helper(JitHelperId::CompactPutById);
                self.a.cbz_w(0, miss);
            }
            GetByVal { dst, obj, .. } | GetByIdx { dst, obj, .. } => {
                let miss = self.retry(flow, i)?;
                self.a.mov_x(0, X_VM);
                self.a.mov_x(1, X_CAGE);
                self.load(2, obj);
                if let GetByVal { key, .. } = op {
                    self.load(3, key);
                }
                if let GetByIdx { idx, .. } = op {
                    self.a.mov_imm64(3, f64::from(idx).to_bits());
                }
                self.a.add_x_imm(4, X_SP, RESULT);
                self.helper(JitHelperId::CompactGetByVal);
                self.a.cmp_w_imm(0, 1);
                self.a.b_cond(ArmCond::Ne, miss);
                self.a.ldr_x(9, X_SP, RESULT);
                self.store(dst, 9);
            }
            GetLength { dst, obj } if self.mode.dynamic() => self.length(flow, i, obj, dst)?,
            GetLength { dst, obj } => {
                let miss = self.retry(flow, i)?;
                self.load(9, obj);
                let read = self.a.buf.new_label();
                if self.mode.regions() {
                    self.a.cmp_pointer_tag(9, 10, VAL_PTAG_STRING);
                    self.a.b_cond(ArmCond::Eq, read);
                }
                self.a.cmp_pointer_tag(9, 10, VAL_PTAG_OBJECT);
                self.a.b_cond(ArmCond::Ne, miss);
                self.a.cbz_w(9, miss);
                self.a.add_x_uxtw(9, X_CAGE, 9);
                self.a.ldrb_w(10, 9, 0);
                self.a.cmp_w_imm(10, CELL_ARRAY.into());
                self.a.b_cond(ArmCond::Ne, miss);
                if self.mode.regions() {
                    let ready = self.a.buf.new_label();
                    self.a.b(ready);
                    self.a.buf.bind(read);
                    self.a.add_x_uxtw(9, X_CAGE, 9);
                    self.a.buf.bind(ready);
                } else {
                    self.a.buf.bind(read);
                }
                self.a.ldr_w(9, 9, 4);
                self.a.ucvtf_d_w(0, 9);
                self.a.str_d(0, SLOTS, u32::from(dst) * 8);
            }
            NewObjectWithBuffer { dst, tid } => {
                let point = self.checkpoint(flow, i, Phase::Before)?;
                self.publish(pc);
                self.a.mov_x(0, X_VM);
                self.a.mov_imm64(1, tid.into());
                self.helper(JitHelperId::SlowNewObjectBuf);
                self.status();
                self.reload(point.function);
                self.store(dst, 0);
            }
            PutOwnBySlot { obj, slot, val } => {
                let point = self.checkpoint(flow, i, Phase::Before)?;
                self.publish(pc);
                self.a.mov_x(0, X_VM);
                self.load(1, obj);
                self.a.mov_imm64(2, slot.into());
                self.load(3, val);
                self.helper(JitHelperId::SlowPutOwnSlot);
                self.status();
                self.reload(point.function);
                self.remember(i, val);
            }
            Add { dst, a, b }
            | AddN { dst, a, b }
            | Sub { dst, a, b }
            | SubN { dst, a, b }
            | Mul { dst, a, b }
            | MulN { dst, a, b }
            | Div { dst, a, b }
            | DivN { dst, a, b } => {
                let miss = self.retry(flow, i)?;
                self.number(0, a, miss);
                self.number(1, b, miss);
                match op {
                    Add { .. } | AddN { .. } => self.a.fadd_d(0, 0, 1),
                    Sub { .. } | SubN { .. } => self.a.fsub_d(0, 0, 1),
                    Mul { .. } | MulN { .. } => self.a.fmul_d(0, 0, 1),
                    _ => self.a.fdiv_d(0, 0, 1),
                }
                self.result(dst);
            }
            AddI8N { dst, src, imm } => {
                let miss = self.retry(flow, i)?;
                self.number(0, src, miss);
                self.a.mov_imm64(10, f64::from(imm).to_bits());
                self.a.fmov_d_x(1, 10);
                self.a.fadd_d(0, 0, 1);
                self.result(dst);
            }
            _ if self.mode.regions() => self.extended(flow, i)?,
            _ => return Err(reject(pc, "unsupported operation")),
        }
        Ok(())
    }

    fn capture(&mut self, dst: u8, idx: u8) {
        self.a.ldr_x(9, X_FP, FP_OFF_CLOSURE as u32);
        self.a.add_x_uxtw(10, X_CAGE, 9);
        self.a
            .ldr_w(9, 10, CL_OFF_UPVALS as u32 + u32::from(idx) * 4);
        self.a.unpack_sv(None);
        self.store(dst, 9);
    }

    pub(super) fn status(&mut self) {
        let ok = self.a.buf.new_label();
        self.a.ldr_w(9, X_VM, VM_OFF_STATUS as u32);
        self.a.cbz_w(9, ok);
        self.a.mov_w(0, 9);
        self.a.b(self.done);
        self.a.buf.bind(ok);
    }

    fn constant(&mut self, dst: u8, bits: u64) {
        self.a.mov_imm64(9, bits);
        self.store(dst, 9);
    }

    pub(super) fn number(&mut self, d: u32, reg: u8, miss: Label) {
        self.load(9, reg);
        self.a.mov_imm64(10, VAL_FIRST_TAG_BITS);
        self.a.cmp_x(9, 10);
        self.a.b_cond(ArmCond::Cs, miss);
        self.a.fmov_d_x(d, 9);
    }

    pub(super) fn strict(&mut self, left: u8, right: u8) {
        self.a.mov_x(0, X_VM);
        self.load(1, left);
        self.load(2, right);
        self.helper(JitHelperId::SlowStrictEq);
    }

    pub(super) fn result(&mut self, dst: u8) {
        self.a.fcmp_d(0, 0);
        self.a.fmov_x_d(9, 0);
        self.a.mov_imm64(10, VAL_CANONICAL_NAN);
        self.a.csel_x(9, 9, 10, ArmCond::Vc);
        self.store(dst, 9);
    }
}
