//! @ref LLP 0032.003#2.2 — private view checks cover a call-free sequence in one block.
use super::*;
use ibex_heap::{FLAG_AB_RESIZABLE, FLAG_AB_SHARED, FLAG_TA_AUTO_LEN, TypedArrayKind};

#[cfg(not(feature = "jit"))]
mod gather;
mod writes;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Access {
    Read,
    Write,
}

// These caller-saved registers are outside ALLOC_GP, X_FP_REGS, the x9..x13
// arithmetic scratch set and linker temporaries x16/x17. A call invalidates all three.
const BASE: u32 = 15;
const LEN: u32 = 7;
const KIND: u32 = 8;
const BYTE: u32 = TypedArrayKind::Uint8 as u32;
const _: () = assert!(BYTE == 0); // numeric_element uses CBNZ.
const FLOAT: u32 = TypedArrayKind::Float64 as u32;
const SINGLE: u32 = TypedArrayKind::Float32 as u32;
const INT: u32 = TypedArrayKind::Int32 as u32;
const UINT: u32 = TypedArrayKind::Uint32 as u32;

// @ref LLP 0037.000#16 — private to one active native frame. These
// facts cannot outlive a runtime call. The owner is a guard, not a root.
pub(in super::super) struct Views {
    pub(in super::super) shared: bool,
    isolated: bool,
    byte_reads: bool,
    float32: bool,
    entry: Option<Label>,
    #[cfg(not(feature = "jit"))]
    probe: Option<Label>,
    owners: Vec<ValId>,
    pub(in super::super) writes: bool,
    write_entry: Option<Label>,
}

const SIZE: u32 = 24; // receiver, resolved address, length, kind
const SLOT: u32 = 1;
const OWNER: u32 = 2;

impl Views {
    pub(in super::super) fn plan(hir: &HirFunction, spills: u32) -> Self {
        let shared = std::env::var_os("IBEX_AOT_NO_ARM_SHARED_VIEWS").is_none();
        let allow = shared && std::env::var_os("IBEX_AOT_NO_ARM_ISOLATED").is_none();
        let looping = Arm64Emitter::has_backedge(hir);
        let reuse = std::env::var_os("IBEX_AOT_NO_ARM_VIEW_REUSE").is_none();
        // A writer has its own slot after the eight possible read slots.
        // A read hit must never confer permission to write through a view.
        let writes = allow
            && reuse
            && spills + 9 * SIZE + 15 <= 4095
            && std::env::var_os("IBEX_AOT_NO_ARM_STORES").is_none()
            && std::env::var_os("IBEX_AOT_NO_ARM_WRITE_REUSE").is_none()
            && writes::profitable(hir, looping);
        let isolated = allow && (writes || (looping && Arm64Emitter::enough_reads(hir)));
        let mut owners = Vec::new();
        if isolated && spills + 8 * SIZE <= 4095 && reuse {
            // Contiguous groups already keep their descriptor in registers.
            // They must not add frame storage or work at unrelated calls.
            'blocks: for block in &hir.blocks {
                for (at, id) in block.insts.iter().enumerate() {
                    let op = &hir.insts[id.0 as usize];
                    if !op.dead
                        && let HirOp::GetByVal {
                            obj,
                            can_speculate: true,
                            ..
                        } = op.op
                        && !owners.contains(&obj)
                        && Arm64Emitter::group(hir, obj, &block.insts[..at], &block.insts[at + 1..])
                            .is_none()
                    {
                        owners.push(obj);
                        if owners.len() == 8 {
                            break 'blocks;
                        }
                    }
                }
            }
        }
        // A comparison of two indexed values is a common byte search.
        // Only this prediction pays for another dispatch arm.
        let byte_reads = std::env::var_os("IBEX_AOT_NO_ARM_BYTE_VIEW").is_none()
            && hir.insts.iter().any(|i| {
                !i.dead
                    && matches!(
                        i.op, HirOp::TaggedStrictEq { a, b } | HirOp::TaggedStrictNeq { a, b }
                        if matches!(hir.inst(a).op, HirOp::GetByVal { .. })
                            && matches!(hir.inst(b).op, HirOp::GetByVal { .. })
                    )
            });
        Self {
            shared,
            isolated,
            byte_reads,
            // @ref LLP 0037.000#37 — unrolled transforms often use
            // Float32. Adding this arm to integer loops costs work.
            float32: writes && !looping,
            entry: None,
            #[cfg(not(feature = "jit"))]
            probe: None,
            owners,
            writes,
            write_entry: None,
        }
    }

    fn slots(&self) -> u32 {
        self.owners.len() as u32 + u32::from(self.writes)
    }

    pub(in super::super) fn bytes(&self) -> u32 {
        (self.slots() * SIZE).next_multiple_of(16)
    }

    // The frame pointer is fixed even during an outgoing call with stack
    // arguments. Only the receiver is used to decide validity. No helper
    // may re-enter JS or relocate a buffer with a valid slot remaining.
    pub(in super::super) fn invalidate(&self, a: &mut Arm64Asm<'_>, saved: exit::SavedPairs) {
        if self.slots() != 0 {
            a.sub_x_imm(X_TMP, X_FP_REG, saved.below_fp() + self.bytes());
            for slot in 0..self.slots() {
                a.str_x(X_ZR, X_TMP, slot * SIZE);
            }
        }
    }
}

// @ref LLP 0037.000#38 — shared by the contiguous reader and the
// estimate of complete access sequences around calls.
fn register_only(op: &HirOp) -> bool {
    matches!(
        op,
        HirOp::ConstF64(_)
            | HirOp::ConstTagged(_)
            | HirOp::ConstI32(_)
            | HirOp::GuardNum { .. }
            | HirOp::BoxF64(_)
            | HirOp::I32ToF64(_)
            | HirOp::U32ToF64(_)
            | HirOp::F64Bin {
                op: NumBinOp::Add | NumBinOp::Sub | NumBinOp::Mul | NumBinOp::Div,
                ..
            }
    )
}

impl Arm64Emitter<'_> {
    // Scan symmetrically so every read in the group agrees on membership.
    // At most 3 gaps of 16 instructions in either direction. Even a pure
    // remainder can call out, so only admit known register-only operations.
    fn neighboring_reads<'a>(
        hir: &HirFunction,
        obj: ValId,
        ids: impl Iterator<Item = &'a InstId>,
    ) -> usize {
        let mut gap = 0;
        let mut count = 0;
        for id in ids {
            let inst = &hir.insts[id.0 as usize];
            if gap == 16 {
                break;
            }
            gap += 1;
            if inst.dead {
                continue;
            }
            match inst.op {
                HirOp::GetByVal {
                    obj: other,
                    can_speculate: true,
                    ..
                } if other == obj => {
                    count += 1;
                    if count == 3 {
                        break;
                    }
                    gap = 0;
                }
                _ if register_only(&inst.op) => {}
                _ => break,
            }
        }
        count
    }

    // Membership and whether this instruction starts the group.
    fn group(hir: &HirFunction, obj: ValId, prefix: &[InstId], suffix: &[InstId]) -> Option<bool> {
        let before = Self::neighboring_reads(hir, obj, prefix.iter().rev());
        (before + Self::neighboring_reads(hir, obj, suffix.iter()) >= 3).then_some(before == 0)
    }

    // @ref LLP 0032.003#2.3 — reject shared, resizable and detached buffers.
    // A copied view handle is useful only while it matches its live backing.
    pub(in super::super) fn private_view(&mut self, slow: Label) {
        self.access_view(slow, Access::Read);
    }

    #[cfg(not(feature = "jit"))]
    pub(in super::super) fn private_writer(&mut self, slow: Label) {
        self.access_view(slow, Access::Write);
    }

    fn access_view(&mut self, slow: Label, access: Access) {
        let bytes = access == Access::Write || self.views.byte_reads;
        let frozen = if access == Access::Write {
            C_FLAG_FROZEN
        } else {
            0
        };
        let mut a = Arm64Asm::new(&mut self.buf);
        a.cmp_pointer_tag(X_SCR0, X_SCR2, VAL_PTAG_OBJECT);
        a.b_cond(ArmCond::Ne, slow);
        a.cbz_w(X_SCR0, slow);
        a.add_x_uxtw(X_SCR2, X_CAGE, X_SCR0);
        a.ldr_w(KIND, X_SCR2, 0);
        a.mov_imm64(X_SCR1, u64::from(0xff | FLAG_TA_AUTO_LEN | frozen));
        a.and_w(X_SCR1, KIND, X_SCR1);
        a.cmp_w_imm(X_SCR1, u32::from(CELL_TYPED_ARRAY));
        a.b_cond(ArmCond::Ne, slow);
        a.lsr_w_imm(KIND, KIND, 16);
        let buffer = a.buf.new_label();
        a.cmp_w_imm(KIND, FLOAT);
        a.b_cond(ArmCond::Eq, buffer);
        a.cmp_w_imm(KIND, INT);
        a.b_cond(ArmCond::Eq, buffer);
        a.cmp_w_imm(KIND, UINT);
        if self.views.float32 {
            a.b_cond(ArmCond::Eq, buffer);
            a.cmp_w_imm(KIND, SINGLE);
        }
        if bytes {
            a.b_cond(ArmCond::Eq, buffer);
            a.cmp_w_imm(KIND, BYTE);
        }
        a.b_cond(ArmCond::Ne, slow);
        a.buf.bind(buffer);
        a.ldr_w(X_SCR3, X_SCR2, TA_OFF_BUFFER as u32);
        a.cbz_w(X_SCR3, slow);
        a.add_x(X_SCR3, X_CAGE, X_SCR3);
        a.ldr_w(X_SCR0, X_SCR3, 0);
        a.mov_imm64(X_SCR1, u64::from(0xff | FLAG_AB_RESIZABLE | FLAG_AB_SHARED));
        a.and_w(X_SCR0, X_SCR0, X_SCR1);
        a.cmp_w_imm(X_SCR0, u32::from(CELL_ARRAY_BUFFER));
        a.b_cond(ArmCond::Ne, slow);
        a.ldr_w(X_SCR0, X_SCR3, AB_OFF_EPT as u32);
        a.ldr_w(X_SCR1, X_SCR2, TA_OFF_EPT as u32);
        a.cmp_w(X_SCR0, X_SCR1);
        a.b_cond(ArmCond::Ne, slow);

        // Reuse the checked EPT resolution and wide offset + byte length test.
        self.resolve_view_address(slow);
        let mut a = Arm64Asm::new(&mut self.buf);
        a.mov_x(BASE, X_SCR0);
        a.ldr_w(X_SCR1, X_SCR2, TA_OFF_BYTE_LEN as u32);
        if bytes {
            a.mov_w(X_SCR3, X_SCR1);
        }
        a.lsr_w_imm(LEN, X_SCR1, 3);
        a.lsr_w_imm(X_SCR1, X_SCR1, 2);
        a.cmp_w_imm(KIND, FLOAT);
        a.csel_w(LEN, LEN, X_SCR1, ArmCond::Eq);
        if bytes {
            a.cmp_w_imm(KIND, BYTE);
            a.csel_w(LEN, X_SCR3, LEN, ArmCond::Eq);
        }
        a.ldr_w(X_SCR1, X_SCR2, 4);
        a.cmp_w(LEN, X_SCR1);
        a.csel_w(LEN, LEN, X_SCR1, ArmCond::Cc);
    }

    // @ref LLP 0037.000#17 — probing does not imply the indexed
    // operation executes. A miss forces the original in-loop bounds
    // check to fail only if the read is actually reached.
    #[cfg(not(feature = "jit"))]
    pub(in super::super) fn try_loop_view(&mut self, dst: ValId, ta: ValId, kind: u8) {
        // Share one private-view validator across all preheader probes.
        // It is a frame-local leaf, like the isolated element reader.
        let probe = if let Some(label) = self.views.probe {
            label
        } else {
            let entry = self.buf.new_label();
            let fail = self.buf.new_label();
            self.views.probe = Some(entry);
            self.buf.set_section(Section::Far);
            self.buf.bind(entry);
            self.private_view(fail);
            let mut a = Arm64Asm::new(&mut self.buf);
            a.ret();
            a.buf.bind(fail);
            a.mov_x(BASE, X_ZR);
            a.ret();
            a.buf.set_section(Section::Hot);
            entry
        };
        let absent = self.buf.new_label();
        let join = self.buf.new_label();
        let ready = self.buf.new_label();
        // Keep the live owner across the leaf. A preceding read may
        // already have validated this exact view in the current frame.
        self.load_gp(OWNER, ta);
        let mut a = Arm64Asm::new(&mut self.buf);
        if let Some(slot) = self.views.owners.iter().position(|v| *v == ta) {
            let check = a.buf.new_label();
            let off = self.frame_bytes - self.views.bytes() + slot as u32 * SIZE;
            a.ldr_x(X_SCR1, X_SP, off);
            a.cbz_w(X_SCR1, check);
            a.cmp_x(X_SCR1, OWNER);
            a.b_cond(ArmCond::Ne, check);
            a.ldr_x(BASE, X_SP, off + 8);
            a.ldr_w(LEN, X_SP, off + 16);
            a.ldr_w(KIND, X_SP, off + 20);
            a.b(ready);
            a.buf.bind(check);
        }
        a.mov_x(X_SCR0, OWNER);
        a.bl(probe);
        a.cbz_x(BASE, join);
        a.buf.bind(ready);
        a.cmp_w_imm(KIND, u32::from(kind));
        a.b_cond(ArmCond::Ne, absent);
        // Both paths clamp LEN to the byte range. ViewLen may use
        // the header only when it agrees with the checked bound.
        a.add_x_uxtw(X_SCR2, X_CAGE, OWNER);
        a.ldr_w(X_SCR1, X_SCR2, 4);
        a.cmp_w(LEN, X_SCR1);
        a.b_cond(ArmCond::Eq, join);
        a.buf.bind(absent);
        a.mov_x(BASE, X_ZR);
        a.buf.bind(join);
        self.store_gp(dst, BASE);
    }

    #[cfg(not(feature = "jit"))]
    pub(in super::super) fn loop_view_len(&mut self, dst: ValId, ta: ValId, data_ptr: ValId) {
        let join = self.buf.new_label();
        self.load_gp(X_SCR0, data_ptr);
        Arm64Asm::new(&mut self.buf).cbz_x(X_SCR0, join);
        self.load_gp(X_SCR2, ta);
        let mut a = Arm64Asm::new(&mut self.buf);
        a.add_x_uxtw(X_SCR2, X_CAGE, X_SCR2);
        a.ldr_w(X_SCR0, X_SCR2, 4);
        a.buf.bind(join);
        self.store_gp(dst, X_SCR0);
    }

    fn has_backedge(hir: &HirFunction) -> bool {
        hir.blocks.iter().any(|b| {
            matches!(
                b.term,
                Terminator::Jump {
                    is_backedge: true,
                    ..
                } | Terminator::Branch {
                    then_backedge: true,
                    ..
                } | Terminator::Branch {
                    else_backedge: true,
                    ..
                }
            )
        })
    }

    fn enough_reads(hir: &HirFunction) -> bool {
        hir.insts
            .iter()
            .filter(|i| {
                !i.dead
                    && matches!(
                        i.op,
                        HirOp::GetByVal {
                            can_speculate: true,
                            ..
                        }
                    )
            })
            .nth(3)
            .is_some()
    }

    // @ref LLP 0037.000#16 — the view cannot survive a call, but a
    // function can share the instructions that check it. BL overwrites
    // only the saved link and uses caller scratch. The local leaf never
    // allocates, calls another helper, or changes the frame or fuel.
    fn isolated_read(&mut self, dst: ValId, obj: ValId, key: ValId, miss: Label) {
        let entry = if let Some(label) = self.views.entry {
            label
        } else {
            let entry = self.buf.new_label();
            let fail = self.buf.new_label();
            self.views.entry = Some(entry);
            self.buf.set_section(Section::Far);
            self.buf.bind(entry);
            self.checked_owner(fail, Access::Read);
            self.numeric_element(fail);
            let mut a = Arm64Asm::new(&mut self.buf);
            a.mov_imm64(0, 1);
            a.ret();
            a.buf.bind(fail);
            a.mov_w(0, X_ZR);
            a.ret();
            self.buf.set_section(Section::Hot);
            entry
        };
        let slow = self.buf.new_label();
        let done = self.buf.new_label();
        self.load_gp(X_SCR0, obj);
        self.load_fp(D_SCR0, key);
        let mut a = Arm64Asm::new(&mut self.buf);
        // The first eight receivers have separate slots. More may reuse
        // the first since every hit compares the full live tagged value.
        if !self.views.owners.is_empty() {
            let slot = self
                .views
                .owners
                .iter()
                .position(|v| *v == obj)
                .unwrap_or(0) as u32;
            a.add_x_imm(
                SLOT,
                X_SP,
                self.frame_bytes - self.views.bytes() + slot * SIZE,
            );
        }
        a.bl(entry);
        a.cbz_w(0, slow);
        a.buf.bind(done);
        self.store_gp(dst, X_SCR0);
        self.buf.set_section(Section::Far);
        self.buf.bind(slow);
        self.probe_indexed(obj, key, miss);
        Arm64Asm::new(&mut self.buf).b(done);
        self.buf.set_section(Section::Hot);
    }

    fn checked_owner(&mut self, fail: Label, access: Access) {
        if access == Access::Read && self.views.owners.is_empty() {
            self.private_view(fail);
            return;
        }
        let mut a = Arm64Asm::new(&mut self.buf);
        let check = a.buf.new_label();
        let ready = a.buf.new_label();
        a.ldr_x(X_SCR1, SLOT, 0);
        a.cbz_w(X_SCR1, check);
        a.cmp_x(X_SCR1, X_SCR0);
        a.b_cond(ArmCond::Ne, check);
        a.ldr_x(BASE, SLOT, 8);
        a.ldr_w(LEN, SLOT, 16);
        a.ldr_w(KIND, SLOT, 20);
        a.b(ready);
        a.buf.bind(check);
        a.mov_x(OWNER, X_SCR0);
        self.access_view(fail, access);
        let mut a = Arm64Asm::new(&mut self.buf);
        a.str_x(OWNER, SLOT, 0);
        a.str_x(BASE, SLOT, 8);
        a.str_w(LEN, SLOT, 16);
        a.str_w(KIND, SLOT, 20);
        a.buf.bind(ready);
    }

    // D_SCR0 holds the tagged index. Round-tripping rejects fractions,
    // negatives and nonnumbers. Numeric -0 compares equal to index zero.
    fn check_index(&mut self, slow: Label) {
        let mut a = Arm64Asm::new(&mut self.buf);
        a.fcvtzs_x_d(X_SCR3, D_SCR0);
        a.ucvtf_d_w(D_SCR1, X_SCR3);
        a.fcmp_d(D_SCR0, D_SCR1);
        a.b_cond(ArmCond::Ne, slow);
        a.cmp_w(X_SCR3, LEN);
        a.b_cond(ArmCond::Cs, slow);
    }

    // On success X_SCR0 holds the result.
    fn numeric_element(&mut self, slow: Label) {
        let bytes = self.views.byte_reads;
        let word = self.buf.new_label();
        let signed = self.buf.new_label();
        let done = self.buf.new_label();
        let section = self.buf.active;
        self.check_index(slow);
        let mut a = Arm64Asm::new(&mut self.buf);
        a.cmp_w_imm(KIND, FLOAT);
        a.b_cond(ArmCond::Ne, word);
        a.ldr_d_scaled(D_SCR0, BASE, X_SCR3);
        a.fcmp_d(D_SCR0, D_SCR0);
        a.b_cond(ArmCond::Vs, slow); // CompactGetByVal canonicalizes every NaN.
        a.fmov_x_d(X_SCR0, D_SCR0);
        if section == Section::Far {
            a.b(done);
        }
        a.buf.set_section(Section::Far);
        a.buf.bind(word);
        let wide = a.buf.new_label();
        let unsigned = a.buf.new_label();
        if bytes {
            a.cbnz_w(KIND, wide);
            a.add_x_uxtw(X_SCR0, BASE, X_SCR3);
            a.ldrb_w(X_SCR0, X_SCR0, 0);
            a.b(unsigned);
        }
        a.buf.bind(wide);
        if self.views.float32 {
            let integer = a.buf.new_label();
            a.cmp_w_imm(KIND, SINGLE);
            a.b_cond(ArmCond::Ne, integer);
            a.ldr_s_scaled(D_SCR0, BASE, X_SCR3);
            a.fcvt_d_s(D_SCR0, D_SCR0);
            a.fcmp_d(D_SCR0, D_SCR0);
            a.b_cond(ArmCond::Vs, slow);
            a.fmov_x_d(X_SCR0, D_SCR0);
            a.b(done);
            a.buf.bind(integer);
        }
        a.ldr_w_scaled(X_SCR0, BASE, X_SCR3);
        a.cmp_w_imm(KIND, INT);
        a.b_cond(ArmCond::Eq, signed);
        a.buf.bind(unsigned);
        a.ucvtf_d_w(D_SCR0, X_SCR0);
        a.fmov_x_d(X_SCR0, D_SCR0);
        a.b(done);
        a.buf.bind(signed);
        a.scvtf_d_w(D_SCR0, X_SCR0);
        a.fmov_x_d(X_SCR0, D_SCR0);
        if section == Section::Hot {
            a.b(done);
        }
        a.buf.set_section(section);
        a.buf.bind(done);
    }

    pub(in super::super) fn aot_indexed_load(
        &mut self,
        dst: ValId,
        obj: ValId,
        key: ValId,
        miss: Label,
        prefix: &[InstId],
        suffix: &[InstId],
    ) {
        debug_assert_eq!(self.hir.val_ty(key).repr, Repr::Tagged);
        let Some(first) = Self::group(self.hir, obj, prefix, suffix).filter(|_| self.views.shared)
        else {
            if self.views.isolated {
                self.isolated_read(dst, obj, key, miss);
            } else {
                self.compact_indexed_load(dst, obj, key, miss);
            }
            return;
        };
        let slow = self.buf.new_label();
        let done = self.buf.new_label();
        if first {
            self.load_gp(X_SCR0, obj);
            self.private_view(slow);
        }
        self.load_fp(D_SCR0, key);
        self.numeric_element(slow);
        self.buf.set_section(Section::Far);
        self.buf.bind(slow);
        self.probe_indexed(obj, key, miss);
        let mut a = Arm64Asm::new(&mut self.buf);
        // After the call force every remaining read down its own compact
        // path, even if the helper returned a value for an unrelated type.
        a.mov_w(LEN, X_ZR);
        a.b(done);
        a.buf.set_section(Section::Hot);
        a.buf.bind(done);
        self.store_gp(dst, X_SCR0);
    }
}

#[cfg(all(test, not(feature = "jit")))]
mod tests {
    use super::*;
    use crate::{
        CompileConfig, build::BuildConfig, compile_function_detailed, snapshot::FeedbackSnapshot,
    };

    pub(super) fn compile(source: &str) -> CompiledCode {
        let bc = ibex_compile::compile_source(
            source,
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
        compile_function_detailed(&view, 1, &FeedbackSnapshot::default(), cfg)
            .unwrap()
            .2
    }

    pub(super) fn count(bytes: &[u8], emit: impl FnOnce(&mut Arm64Asm<'_>)) -> usize {
        let mut buf = CodeBuf::new();
        emit(&mut Arm64Asm::new(&mut buf));
        bytes
            .windows(buf.hot.len())
            .step_by(4)
            .filter(|w| *w == buf.hot)
            .count()
    }

    #[test]
    fn each_path_checks_both_views_and_each_read_has_its_own_fallback() {
        let code = compile(
            r#"
            function read(f, t, p, i, j, k, l) {
                const a=t[i], b=t[j], c=t[k], d=t[l];
                return f(p[a*2],p[a*2+1],p[b*2],p[b*2+1],p[c*2],p[c*2+1],p[d*2],p[d*2+1]);
            }
        "#,
        );
        let (hot, cold) = code.bytes.split_at(code.hot_len);
        let pairs = count(hot, |a| a.ldp_d(16, 17, X_SCR0));
        assert_eq!(
            count(hot, |a| a.ldr_w(X_SCR0, X_SCR3, AB_OFF_EPT as u32)),
            2 + 2 * pairs
        );
        assert_eq!(count(hot, |a| a.ldr_d_scaled(D_SCR0, BASE, X_SCR3)), 12);
        assert_eq!(count(cold, |a| a.ldr_w_scaled(X_SCR0, BASE, X_SCR3)), 12);
        assert_eq!(count(cold, |a| a.mov_w(LEN, X_ZR)), 12);
    }

    #[test]
    fn indexed_equality_adds_an_unsigned_byte_arm() {
        let code = compile(
            r#"
            function find(a,b,i) {
                do {
                    if (a[i] === b[i] && a[i+1] === b[i+1]) return i;
                } while (++i < 4);
                return -1;
            }
        "#,
        );
        let n = count(&code.bytes, |a| a.ldrb_w(X_SCR0, X_SCR0, 0));
        assert_eq!(
            n > 0,
            std::env::var_os("IBEX_AOT_NO_ARM_BYTE_VIEW").is_none()
        );
    }

    #[test]
    fn separate_views_share_code_but_have_independent_misses() {
        let code = compile(
            r#"
            function measure(a,b,c,d,k) {
                let sum = 0;
                for (let j=0; j<3; ++j) sum = sum + (a[k]-b[k]) + (c[k]-d[k]);
                return sum;
            }
        "#,
        );
        let (hot, cold) = code.bytes.split_at(code.hot_len);
        let targets: Vec<_> = hot
            .as_chunks::<4>()
            .0
            .iter()
            .enumerate()
            .filter_map(|(i, bytes)| {
                let word = u32::from_le_bytes(*bytes);
                if word >> 26 != 0b100101 {
                    return None;
                } // BL imm26, relative to this instruction
                Some(4 * i + 4 * (word & 0x03ff_ffff) as usize)
            })
            .collect();
        let active = std::env::var_os("IBEX_AOT_NO_ARM_ISOLATED").is_none()
            && std::env::var_os("IBEX_AOT_NO_ARM_SHARED_VIEWS").is_none();
        assert_eq!(targets.len(), if active { 4 } else { 0 });
        let helper =
            |a: &mut Arm64Asm<'_>| a.ldr_x(X_TMP, X_TMP, JitHelperId::CompactGetByVal as u32 * 8);
        assert_eq!(count(if active { cold } else { hot }, helper), 4);
        if active {
            assert!(
                targets
                    .iter()
                    .all(|&t| t == targets[0] && (hot.len()..code.bytes.len()).contains(&t))
            );
            assert_eq!(
                count(cold, |a| a.ldr_w(X_SCR0, X_SCR3, AB_OFF_EPT as u32)),
                1
            );
            let reader = &code.bytes[targets[0]..];
            let end = reader
                .as_chunks::<4>()
                .0
                .iter()
                .position(|op| *op == 0xd65f03c0u32.to_le_bytes())
                .unwrap()
                * 4;
            assert_eq!(count(&reader[..end], |a| a.scvtf_d_w(D_SCR0, X_SCR0)), 1);
        }
    }

    #[test]
    fn no_shared_view_across_calls_control_edges_or_remainder_helpers() {
        for barrier in ["f(t);", "if (i) return f(t);", "i = i % j;", "t[j] = i;"] {
            let code = compile(&format!(
                r#"
                function read(t, i, j, f) {{
                    const a = t[i], b = t[j];
                    {barrier}
                    return a * b * t[i] * t[j];
                }}
            "#
            ));
            assert_eq!(
                count(&code.bytes, |a| a.ldr_d_scaled(D_SCR0, BASE, X_SCR3)),
                0,
                "unexpected view reuse through {barrier}"
            );
        }
    }
}
