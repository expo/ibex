//! @ref LLP 0037.000.000#3 — keep supported paths native. A missing
//! operation ends only the path that reaches its bytecode PC.
use super::*;

impl Lower<'_> {
    pub(super) fn nullish(&mut self, reg: u8, matches: bool, target: Label) {
        self.load(9, reg);
        let done = self.a.buf.new_label();
        self.a.mov_imm64(10, VAL_ETAG_UNDEFINED);
        self.a.cmp_x(9, 10);
        self.a
            .b_cond(ArmCond::Eq, if matches { target } else { done });
        self.a.mov_imm64(10, VAL_ETAG_NULL);
        self.a.cmp_x(9, 10);
        self.a
            .b_cond(if matches { ArmCond::Eq } else { ArmCond::Ne }, target);
        self.a.buf.bind(done);
    }

    pub(super) fn extended(&mut self, flow: &Flow<'_>, i: usize) -> Result<()> {
        use Op::*;
        let Inst { pc, op, .. } = flow.body().insts[i];
        match op {
            BitAnd { dst, a, b }
            | BitOr { dst, a, b }
            | BitXor { dst, a, b }
            | Shl { dst, a, b }
            | Shr { dst, a, b }
            | UShr { dst, a, b }
                if self.mode.dynamic() =>
            {
                let miss = self.retry(flow, i)?;
                self.number(0, a, miss);
                emit_to_int32(&mut self.a, false);
                self.a.mov_w(12, 9);
                self.number(0, b, miss);
                emit_to_int32(&mut self.a, false);
                match op {
                    BitAnd { .. } => self.a.and_w(9, 12, 9),
                    BitOr { .. } => self.a.orr_w(9, 12, 9),
                    BitXor { .. } => self.a.eor_w(9, 12, 9),
                    Shl { .. } => self.a.lslv_w(9, 12, 9),
                    Shr { .. } => self.a.asrv_w(9, 12, 9),
                    _ => self.a.lsrv_w(9, 12, 9),
                }
                self.integer(dst, matches!(op, UShr { .. }));
            }
            BitAndI8N { dst, src, .. }
            | BitAndU16N { dst, src, .. }
            | BitNot { dst, src }
            | ShlI8 { dst, src, .. }
            | ShrI8 { dst, src, .. }
            | UShrI8 { dst, src, .. }
                if self.mode.dynamic() =>
            {
                let miss = self.retry(flow, i)?;
                self.number(0, src, miss);
                emit_to_int32(&mut self.a, false);
                match op {
                    BitAndI8N { imm, .. } => {
                        self.a.mov_imm64(10, imm as i32 as u32 as u64);
                        self.a.and_w(9, 9, 10);
                    }
                    BitAndU16N { imm, .. } => {
                        self.a.mov_imm64(10, imm.into());
                        self.a.and_w(9, 9, 10);
                    }
                    ShlI8 { imm, .. } => {
                        if imm & 31 != 0 {
                            self.a.lsl_w_imm(9, 9, u32::from(imm) & 31)
                        }
                    }
                    ShrI8 { imm, .. } => self.a.asr_w_imm(9, 9, u32::from(imm) & 31),
                    UShrI8 { imm, .. } => self.a.lsr_w_imm(9, 9, u32::from(imm) & 31),
                    _ => self.a.mvn_w(9, 9),
                }
                self.integer(dst, matches!(op, UShrI8 { .. }));
            }
            RequireObject { src } => {
                let miss = self.retry(flow, i)?;
                self.nullish(src, true, miss);
            }
            LoadGlobal(dst) => {
                self.a.ldr_w(9, X_VM, VM_OFF_GLOBAL_OBJ as u32);
                self.a.movk_x(9, (VAL_PTAG_OBJECT >> 48) as u16, 48);
                self.store(dst, 9);
            }
            GetGlobalById { dst, ic, .. } => {
                let miss = self.retry(flow, i)?;
                self.global(ic, miss);
                self.store(dst, 9);
            }
            LoadStr { dst, sid } => {
                let miss = self.retry(flow, i)?;
                self.a.ldr_x(10, X_VM, VM_OFF_MOD_STRINGS as u32);
                self.a.mov_imm64(9, sid.into());
                self.a.ldr_w_scaled(9, 10, 9);
                self.a.cbz_w(9, miss);
                self.a.movk_x(9, (VAL_PTAG_STRING >> 48) as u16, 48);
                self.store(dst, 9);
            }
            PutByVal { obj, val, .. } | PutByIdx { obj, val, .. } => {
                let miss = self.retry(flow, i)?;
                self.a.mov_x(0, X_VM);
                self.a.mov_x(1, X_CAGE);
                self.load(2, obj);
                if let PutByVal { key, .. } = op {
                    self.load(3, key);
                } else if let PutByIdx { idx, .. } = op {
                    self.a.mov_imm64(3, f64::from(idx).to_bits());
                }
                self.load(4, val);
                self.helper(JitHelperId::CompactPutByVal);
                self.a.cbz_w(0, miss);
            }
            StrictEq { dst, a, b } | StrictNeq { dst, a, b } => {
                self.strict(a, b);
                self.a.cmp_w_imm(0, 0);
                self.boolean(
                    dst,
                    if matches!(op, StrictEq { .. }) {
                        ArmCond::Ne
                    } else {
                        ArmCond::Eq
                    },
                );
            }
            Not { dst, src } => {
                self.a.mov_x(0, X_VM);
                self.load(1, src);
                self.helper(JitHelperId::SlowToBool);
                self.a.cmp_w_imm(0, 0);
                self.boolean(dst, ArmCond::Eq);
            }
            Lt { dst, a, b } | Le { dst, a, b } | Gt { dst, a, b } | Ge { dst, a, b } => {
                let miss = self.retry(flow, i)?;
                self.number(0, a, miss);
                self.number(1, b, miss);
                self.a.fcmp_d(0, 1);
                self.boolean(
                    dst,
                    match op {
                        Lt { .. } => ArmCond::Cc,
                        Le { .. } => ArmCond::Ls,
                        Gt { .. } => ArmCond::Gt,
                        _ => ArmCond::Ge,
                    },
                );
            }
            IncDec { dst, old: src, .. } | Neg { dst, src } => {
                let miss = self.retry(flow, i)?;
                self.number(0, src, miss);
                match op {
                    Neg { .. } => self.a.fneg_d(0, 0),
                    IncDec { delta, .. } if delta != 0 => {
                        self.a.mov_imm64(9, f64::from(delta).to_bits());
                        self.a.fmov_d_x(1, 9);
                        self.a.fadd_d(0, 0, 1);
                    }
                    _ => {}
                }
                self.result(dst);
            }
            _ => {
                use JitHelperId::*;
                // Helpers here perform a complete VM operation and cannot
                // suspend inside guest code. Keep all inputs in rooted slots.
                let (helper, dst) = match op {
                    NewArray { dst, cap } => {
                        self.a.mov_imm64(1, cap.into());
                        (SlowNewArray, Some(dst))
                    }
                    NewArrayWithBuffer { dst, tid } => {
                        self.a.mov_imm64(1, tid.into());
                        (SlowNewArrayBuf, Some(dst))
                    }
                    NewObject { dst, cap } => {
                        self.a.mov_imm64(1, cap.into());
                        (SlowNewObject, Some(dst))
                    }
                    ArrayPush { arr, val } => {
                        self.load(1, arr);
                        self.load(2, val);
                        (SlowArrayPush, None)
                    }
                    NewCell { dst, src } => {
                        self.load(1, src);
                        (SlowNewCell, Some(dst))
                    }
                    StoreCell { cell, val } => {
                        self.load(1, cell);
                        self.load(2, val);
                        (SlowStoreCell, None)
                    }
                    NewClosure { dst, fn_id, nuv } => {
                        self.a.mov_imm64(1, fn_id.into());
                        self.a.mov_imm64(2, nuv.into());
                        (SlowNewClosure, Some(dst))
                    }
                    NewClosure1 { dst, fn_id, uv } => {
                        self.a.mov_imm64(1, fn_id.into());
                        self.load(2, uv);
                        (SlowNewClosure1, Some(dst))
                    }
                    TypeOf { dst, src } => {
                        self.load(1, src);
                        (SlowTypeof, Some(dst))
                    }
                    _ => return Err(reject(pc, "unsupported operation")),
                };
                let point = self.checkpoint(flow, i, Phase::Before)?;
                self.publish(pc);
                self.a.mov_x(0, X_VM);
                self.helper(helper);
                self.status();
                self.reload(point.function);
                if let Some(dst) = dst {
                    self.store(dst, 0);
                }
            }
        }
        Ok(())
    }

    fn integer(&mut self, dst: u8, unsigned: bool) {
        if unsigned {
            self.a.ucvtf_d_w(0, 9);
        } else {
            self.a.scvtf_d_w(0, 9);
        }
        self.a.str_d(0, SLOTS, u32::from(dst) * 8);
    }

    fn boolean(&mut self, dst: u8, condition: ArmCond) {
        self.a.cset_w(9, condition);
        self.a.mov_imm64(10, VAL_ETAG_FALSE);
        self.a.orr_x(9, 9, 10);
        self.store(dst, 9);
    }

    // Only a live own-data entry can bypass the global resolution path.
    // In particular a missing binding must still raise a ReferenceError.
    fn global(&mut self, ic: u8, miss: Label) {
        self.pic(12, ic);
        let a = &mut self.a;
        a.ldr_w(11, X_VM, VM_OFF_GLOBAL_OBJ as u32);
        a.add_x_uxtw(11, X_CAGE, 11);
        a.ldr_w(9, 11, 4);
        a.ldr_w(10, 12, PIC_OFF_SHAPE_ID as u32);
        a.cbz_w(10, miss);
        a.cmp_w(9, 10);
        a.b_cond(ArmCond::Ne, miss);
        let read = a.buf.new_label();
        a.ldrb_w(9, 12, PIC_OFF_KIND_EPOCH as u32);
        a.cmp_w_imm(9, C_PIC_OWN_INLINE);
        a.b_cond(ArmCond::Eq, read);
        a.cmp_w_imm(9, C_PIC_OWN_OVERFLOW);
        a.b_cond(ArmCond::Ne, miss);
        a.ldr_w(11, 11, OBJ_OFF_OVERFLOW as u32);
        a.cbz_w(11, miss);
        a.add_x_uxtw(11, X_CAGE, 11);
        a.buf.bind(read);
        a.ldr_w(10, 12, PIC_OFF_SLOT as u32);
        a.add_x_imm(11, 11, OBJ_OFF_SLOTS as u32);
        a.ldr_w_scaled(9, 11, 10);
        a.unpack_sv(Some(miss));
    }
}
