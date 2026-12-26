//! Precomputed opcode descriptor tables for Pass 1 (`FAST_PASS1`, `VERIFY_SPECS`) and
//! Pass 4 (`PASS4_META`) bytecode verification, plus the cold exact wire-order Pass-1
//! checker (`verify_one_inst_slow`).
//!
//! All tables are derived at compile time directly from [`crate::spec::spec_for_byte`]
//! so adding or changing an opcode cannot silently drift.

use super::*;
use crate::format::FunctionMeta;

// @ref LLP 0007.012#2.3 — Both passes need the opcode and length.
// Pass 1 checks a prefix of consecutive register bytes, then the remaining
// operands in wire order. Opcode-specific checks still see every immediate.
pub(super) const SPEC_NEEDS_TYPES: u8 = 1;
pub(super) const SPEC_EXTRA_CHECK: u8 = 2;

#[derive(Clone, Copy)]
pub(super) struct VerifySpec {
    pub(super) op: Opcode,
    pub(super) byte_len: u8,
    pub(super) registers: u8,
    pub(super) count: u8,
    pub(super) flags: u8,
    pub(super) checks: [(OperandKind, u8); 2],
}

static VERIFY_SPECS: [Option<VerifySpec>; 256] = {
    let mut plans = [None; 256];
    let mut i = 0;
    while i < plans.len() {
        let byte = i as u8;
        i += 1;
        let Some(spec) = crate::spec::spec_for_byte(byte) else {
            continue;
        };
        let mut flags = 0u8;
        if matches!(
            spec.op,
            Opcode::PutOwnBySlot
                | Opcode::NewCell
                | Opcode::LoadCell
                | Opcode::StoreCell
                | Opcode::GetUpval
                | Opcode::GetUpvals
                | Opcode::NewClosure
                | Opcode::NewClosure8
                | Opcode::NewClosure1
                | Opcode::NewClosure1_8
                | Opcode::SetClosureUpval
        ) {
            flags |= SPEC_NEEDS_TYPES;
        }
        if matches!(
            spec.op,
            Opcode::GetUpvals
                | Opcode::JTypeOf
                | Opcode::JTypeOf8
                | Opcode::ThrowError
                | Opcode::ThrowError8
                | Opcode::IterClose
                | Opcode::DefineOwn
                | Opcode::CallBuiltin
        ) {
            flags |= SPEC_EXTRA_CHECK;
        }
        let mut plan = VerifySpec {
            op: spec.op,
            byte_len: spec.byte_len,
            registers: 0,
            count: 0,
            flags,
            checks: [(OperandKind::U8, 0); 2],
        };
        let mut j = 0;
        while j < spec.operands.len() {
            let operand = &spec.operands[j];
            if j == plan.registers as usize && operand.kind.is_single_reg() {
                assert!(operand.byte_offset as usize == j + 1 && operand.kind.byte_width() == 1);
                plan.registers += 1;
            } else if !matches!(
                operand.kind,
                OperandKind::U8
                    | OperandKind::U16
                    | OperandKind::I8
                    | OperandKind::I16
                    | OperandKind::I32
            ) {
                let k = plan.count as usize;
                assert!(k < plan.checks.len(), "Increase VerifySpec check capacity");
                plan.checks[k] = (operand.kind, operand.byte_offset);
                plan.count += 1;
            }
            j += 1;
        }
        plans[byte as usize] = Some(plan);
    }
    plans
};

#[inline]
pub(super) fn verify_spec(byte: u8) -> Option<&'static VerifySpec> {
    VERIFY_SPECS[byte as usize].as_ref()
}

// Limit-table indices for branchless Pass-1 operand bounds checks (`limits: [u32; 8]`).
pub(super) const LIM_NONE: u8 = 0;
pub(super) const LIM_REG: u8 = 1;
pub(super) const LIM_STR: u8 = 2;
pub(super) const LIM_IC: u8 = 3;
pub(super) const LIM_UPVAL: u8 = 4;
pub(super) const LIM_CONST: u8 = 5;
pub(super) const LIM_OBJ_TMPL: u8 = 6;
pub(super) const LIM_ARR_TMPL: u8 = 7;

pub(super) const F1_NEEDS_TYPES: u8 = 1 << 0;
pub(super) const F1_SPECIAL: u8 = 1 << 1;
pub(super) const F1_TERMINATOR: u8 = 1 << 2;
pub(super) const F1_PUT_OWN_BY_SLOT: u8 = 1 << 3;

/// Compact 8-byte Pass-1 descriptor.
///
/// When `(flags & F1_SPECIAL) == 0` and `pc + 6 <= code.len()`, every operand bounds check
/// required for the opcode is completely covered by checking bytes `1, 2, 3`, `u16` at
/// `offs & 7`, and `u8` at `(offs >> 4) & 7` against `limits[lim]`.
#[derive(Clone, Copy)]
#[repr(C, align(8))]
pub(super) struct FastPass1Spec {
    pub(super) byte_len: u8, // 0 = invalid opcode
    pub(super) flags: u8,
    pub(super) lim1: u8,
    pub(super) lim2: u8,
    pub(super) lim3: u8,
    pub(super) u16_lim: u8,
    pub(super) u8_lim: u8,
    pub(super) offs: u8, // low 4 bits: u16_off (0..=4), high 4 bits: u8_off (0..=5)
}

const EMPTY_PASS1: FastPass1Spec = FastPass1Spec {
    byte_len: 0,
    flags: F1_SPECIAL,
    lim1: LIM_NONE,
    lim2: LIM_NONE,
    lim3: LIM_NONE,
    u16_lim: LIM_NONE,
    u8_lim: LIM_NONE,
    offs: 0,
};

pub(super) static FAST_PASS1: [FastPass1Spec; 256] = {
    let mut table = [EMPTY_PASS1; 256];
    let mut i = 0usize;
    while i < 256 {
        let byte = i as u8;
        i += 1;
        let Some(spec) = crate::spec::spec_for_byte(byte) else {
            continue;
        };
        let mut flags = 0u8;
        if spec.op.is_terminator() {
            flags |= F1_TERMINATOR;
        }
        if matches!(
            spec.op,
            Opcode::PutOwnBySlot
                | Opcode::NewCell
                | Opcode::LoadCell
                | Opcode::StoreCell
                | Opcode::GetUpval
                | Opcode::GetUpvals
                | Opcode::NewClosure
                | Opcode::NewClosure8
                | Opcode::NewClosure1
                | Opcode::NewClosure1_8
                | Opcode::SetClosureUpval
        ) {
            flags |= F1_NEEDS_TYPES;
        }
        if matches!(spec.op, Opcode::PutOwnBySlot) {
            flags |= F1_PUT_OWN_BY_SLOT;
        }
        if spec.byte_len > 6
            || matches!(
                spec.op,
                Opcode::GetUpvals
                    | Opcode::JTypeOf
                    | Opcode::JTypeOf8
                    | Opcode::ThrowError
                    | Opcode::ThrowError8
                    | Opcode::IterClose
                    | Opcode::DefineOwn
                    | Opcode::CallBuiltin
            )
        {
            flags |= F1_SPECIAL;
        }

        let mut lim1 = LIM_NONE;
        let mut lim2 = LIM_NONE;
        let mut lim3 = LIM_NONE;
        let mut u16_lim = LIM_NONE;
        let mut u16_off = 0u8;
        let mut u8_lim = LIM_NONE;
        let mut u8_off = 0u8;

        let mut j = 0usize;
        while j < spec.operands.len() {
            let opnd = &spec.operands[j];
            j += 1;
            let off = opnd.byte_offset;
            match opnd.kind {
                OperandKind::U8
                | OperandKind::I8
                | OperandKind::U16
                | OperandKind::I16
                | OperandKind::I32 => {}
                OperandKind::RegDst
                | OperandKind::RegSrc
                | OperandKind::RegInOut
                | OperandKind::RegCell
                | OperandKind::RegClosure => {
                    if off == 1 && lim1 == LIM_NONE {
                        lim1 = LIM_REG;
                    } else if off == 2 && lim2 == LIM_NONE {
                        lim2 = LIM_REG;
                    } else if off == 3 && lim3 == LIM_NONE {
                        lim3 = LIM_REG;
                    } else if (off == 4 || off == 5) && u8_lim == LIM_NONE {
                        u8_off = off;
                        u8_lim = LIM_REG;
                    } else {
                        flags |= F1_SPECIAL;
                    }
                }
                OperandKind::StrU8
                | OperandKind::AtomU8
                | OperandKind::IcU8
                | OperandKind::UpvalU8
                | OperandKind::ObjTmplU8
                | OperandKind::ArrTmplU8 => {
                    let lim = match opnd.kind {
                        OperandKind::StrU8 | OperandKind::AtomU8 => LIM_STR,
                        OperandKind::IcU8 => LIM_IC,
                        OperandKind::UpvalU8 => LIM_UPVAL,
                        OperandKind::ObjTmplU8 => LIM_OBJ_TMPL,
                        OperandKind::ArrTmplU8 => LIM_ARR_TMPL,
                        _ => unreachable!(),
                    };
                    if off == 1 && lim1 == LIM_NONE {
                        lim1 = lim;
                    } else if off == 2 && lim2 == LIM_NONE {
                        lim2 = lim;
                    } else if off == 3 && lim3 == LIM_NONE {
                        lim3 = lim;
                    } else if (off == 4 || off == 5) && u8_lim == LIM_NONE {
                        u8_off = off;
                        u8_lim = lim;
                    } else {
                        flags |= F1_SPECIAL;
                    }
                }
                OperandKind::ConstU16
                | OperandKind::StrU16
                | OperandKind::AtomU16
                | OperandKind::ObjTmplU16
                | OperandKind::ArrTmplU16 => {
                    let lim = match opnd.kind {
                        OperandKind::ConstU16 => LIM_CONST,
                        OperandKind::StrU16 | OperandKind::AtomU16 => LIM_STR,
                        OperandKind::ObjTmplU16 => LIM_OBJ_TMPL,
                        OperandKind::ArrTmplU16 => LIM_ARR_TMPL,
                        _ => unreachable!(),
                    };
                    if off <= 4 && u16_lim == LIM_NONE {
                        u16_off = off;
                        u16_lim = lim;
                    } else {
                        flags |= F1_SPECIAL;
                    }
                }
                OperandKind::CallBase
                | OperandKind::BuiltinBase
                | OperandKind::FuncU8
                | OperandKind::FuncU16
                | OperandKind::StrU32
                | OperandKind::Rel8
                | OperandKind::Rel16
                | OperandKind::Rel32 => {
                    flags |= F1_SPECIAL;
                }
            }
        }
        assert!(u16_off <= 4 && u8_off <= 5);
        table[byte as usize] = FastPass1Spec {
            byte_len: spec.byte_len,
            flags,
            lim1,
            lim2,
            lim3,
            u16_lim,
            u8_lim,
            offs: u16_off | (u8_off << 4),
        };
    }
    table
};

/// Compact 4-byte Pass-4 metadata table (`1 KiB` total, single indexed load per instruction).
#[derive(Clone, Copy)]
#[repr(C, align(4))]
pub(super) struct Pass4Meta {
    pub(super) op: Opcode,
    pub(super) byte_len: u8,
    pub(super) can_throw: u8,
    _pad: u8,
}

const EMPTY_PASS4_META: Pass4Meta = Pass4Meta {
    op: Opcode::RetUndef,
    byte_len: 0,
    can_throw: 0,
    _pad: 0,
};

const fn op_can_throw_catchable_const(op: Opcode) -> bool {
    !matches!(
        op,
        Opcode::LoadUndef
            | Opcode::LoadNull
            | Opcode::LoadTrue
            | Opcode::LoadFalse
            | Opcode::LoadZero
            | Opcode::LoadOne
            | Opcode::LoadThis
            | Opcode::LoadI8
            | Opcode::LoadI16
            | Opcode::LoadI32
            | Opcode::LoadConstF64
            | Opcode::LoadStr
            | Opcode::LoadStr8
            | Opcode::LoadStr16
            | Opcode::LoadGlobal
            | Opcode::Mov
            | Opcode::Jmp
            | Opcode::Jmp8
            | Opcode::Jmp32
            | Opcode::JTrue
            | Opcode::JTrue8
            | Opcode::JFalse
            | Opcode::JFalse8
            | Opcode::JNullish
            | Opcode::JNullish8
            | Opcode::JNotNullish
            | Opcode::JNotNullish8
            | Opcode::JTypeOf
            | Opcode::JTypeOf8
            | Opcode::Ret
            | Opcode::RetUndef
            | Opcode::LoadCell
            | Opcode::StoreCell
            | Opcode::GetUpval
            | Opcode::GetUpvals
            | Opcode::SetClosureUpval
            | Opcode::NewCell
            | Opcode::NewClosure
            | Opcode::NewClosure0
            | Opcode::NewClosure0_8
            | Opcode::NewClosure8
            | Opcode::NewClosure1
            | Opcode::NewClosure1_8
    )
}

pub(super) static PASS4_META: [Pass4Meta; 256] = {
    let mut table = [EMPTY_PASS4_META; 256];
    let mut i = 0usize;
    while i < 256 {
        let byte = i as u8;
        i += 1;
        let Some(spec) = crate::spec::spec_for_byte(byte) else {
            continue;
        };
        table[byte as usize] = Pass4Meta {
            op: spec.op,
            byte_len: spec.byte_len,
            can_throw: op_can_throw_catchable_const(spec.op) as u8,
            _pad: 0,
        };
    }
    table
};

/// Cold exact wire-order Pass-1 instruction verifier used on special opcodes, tail
/// instructions (`pc + 6 > code.len()`), and any failed fast-path bounds check so error
/// kinds and wire-order precedence remain bit-for-bit identical to spec order.
#[cold]
#[inline(never)]
#[allow(clippy::too_many_arguments)]
pub(super) fn verify_one_inst_slow(
    module: &ModuleView<'_>,
    func_id: u32,
    meta: &FunctionMeta,
    nr: usize,
    code: &[u8],
    pc: usize,
    jumps: &mut Vec<(usize, isize)>,
    closure_targets: &mut Vec<u32>,
    needs_type_flags: &mut u8,
    has_cap_resolve: &mut bool,
) -> Result<usize, VerifyError> {
    let chk_reg = |r: u8| -> Result<(), VerifyError> {
        if check_reg_in_bounds(r, nr) {
            Ok(())
        } else {
            Err(VerifyError::new(
                "inst.reg",
                format!("fn {func_id} pc {pc}: reg r{r} >= num_regs {nr}"),
            ))
        }
    };
    let spec = verify_spec(code[pc]).ok_or_else(|| {
        VerifyError::new(
            "inst.opcode",
            format!("fn {func_id} pc {pc}: unknown opcode 0x{:02x}", code[pc]),
        )
    })?;
    let op = spec.op;
    let len = spec.byte_len as usize;
    if pc + len > code.len() {
        return Err(VerifyError::new(
            "inst.truncated",
            format!("fn {func_id} pc {pc}: {op:?} truncated"),
        ));
    }
    let ins = &code[pc..pc + len];
    // @ref LLP 0005.002#step-1--const-rust-isa-descriptor-table--unified-decodeencode-in-cratesibex-bc — spec-driven Pass 1 bounds checks
    match spec.registers {
        0 => {}
        1 => chk_reg(ins[1])?,
        2 => {
            chk_reg(ins[1])?;
            chk_reg(ins[2])?;
        }
        3 => {
            chk_reg(ins[1])?;
            chk_reg(ins[2])?;
            chk_reg(ins[3])?;
        }
        n => {
            for &r in &ins[1..1 + n as usize] {
                chk_reg(r)?;
            }
        }
    }
    for &(kind, offset) in &spec.checks[..spec.count as usize] {
        let off = offset as usize;
        match kind {
            OperandKind::RegDst
            | OperandKind::RegSrc
            | OperandKind::RegInOut
            | OperandKind::RegCell
            | OperandKind::RegClosure => {
                chk_reg(ins[off])?;
            }
            OperandKind::CallBase => {
                if !check_call_window(ins[off], ins[off + 1], nr) {
                    return Err(VerifyError::new(
                        "inst.call_window",
                        format!("fn {func_id} pc {pc}: call window overflows num_regs {nr}"),
                    ));
                }
            }
            OperandKind::BuiltinBase => {
                if !check_builtin_window(ins[off], ins[off + 1], nr) {
                    return Err(VerifyError::new(
                        "inst.builtin_window",
                        "builtin args overflow",
                    ));
                }
            }
            OperandKind::ConstU16 => {
                if (rd_u16(ins, off) as u32) >= module.header.num_consts {
                    return Err(VerifyError::new("inst.const", "f64 const out of bounds"));
                }
            }
            OperandKind::StrU8 => {
                if (ins[off] as u32) >= module.header.num_strings {
                    return Err(VerifyError::new("inst.str", "string id out of bounds"));
                }
            }
            OperandKind::StrU16 => {
                if (rd_u16(ins, off) as u32) >= module.header.num_strings {
                    return Err(VerifyError::new("inst.str", "string id out of bounds"));
                }
            }
            OperandKind::StrU32 => {
                if rd_u32(ins, off) >= module.header.num_strings {
                    return Err(VerifyError::new("inst.str", "string id out of bounds"));
                }
            }
            OperandKind::AtomU8 => {
                if (ins[off] as u32) >= module.header.num_strings {
                    return Err(VerifyError::new("inst.atom", "property atom out of bounds"));
                }
            }
            OperandKind::AtomU16 => {
                if (rd_u16(ins, off) as u32) >= module.header.num_strings {
                    return Err(VerifyError::new("inst.atom", "property atom out of bounds"));
                }
            }
            OperandKind::ObjTmplU8 => {
                if (ins[off] as u32) >= module.header.num_obj_tmpls {
                    return Err(VerifyError::new(
                        "inst.obj_tmpl",
                        "obj template out of bounds",
                    ));
                }
            }
            OperandKind::ObjTmplU16 => {
                if (rd_u16(ins, off) as u32) >= module.header.num_obj_tmpls {
                    return Err(VerifyError::new(
                        "inst.obj_tmpl",
                        "obj template out of bounds",
                    ));
                }
            }
            OperandKind::ArrTmplU8 => {
                if (ins[off] as u32) >= module.header.num_arr_tmpls {
                    return Err(VerifyError::new(
                        "inst.arr_tmpl",
                        "arr template out of bounds",
                    ));
                }
            }
            OperandKind::ArrTmplU16 => {
                if (rd_u16(ins, off) as u32) >= module.header.num_arr_tmpls {
                    return Err(VerifyError::new(
                        "inst.arr_tmpl",
                        "arr template out of bounds",
                    ));
                }
            }
            OperandKind::FuncU8 | OperandKind::FuncU16 => {
                let target_fn = if kind == OperandKind::FuncU8 {
                    ins[off] as u32
                } else {
                    rd_u16(ins, off) as u32
                };
                let target_upvals = module.function_num_upvalues(target_fn).ok_or_else(|| {
                    VerifyError::new("inst.fn", "closure function id out of bounds")
                })?;
                match op {
                    Opcode::NewClosure if (ins[off + 2] as u16) < target_upvals => {
                        return Err(VerifyError::new(
                            "inst.upval",
                            "NewClosure allocates fewer upvalues than target requires",
                        ));
                    }
                    Opcode::NewClosure8 if (ins[off + 1] as u16) < target_upvals => {
                        return Err(VerifyError::new(
                            "inst.upval",
                            "NewClosure8 allocates fewer upvalues than target requires",
                        ));
                    }
                    Opcode::NewClosure0 | Opcode::NewClosure0_8 if target_upvals > 0 => {
                        return Err(VerifyError::new(
                            "inst.upval",
                            "NewClosure0 target requires upvalues",
                        ));
                    }
                    Opcode::NewClosure1 | Opcode::NewClosure1_8 if target_upvals > 1 => {
                        return Err(VerifyError::new(
                            "inst.upval",
                            "NewClosure1 target requires more than 1 upvalue",
                        ));
                    }
                    _ => {}
                }
                if target_upvals > 0 {
                    closure_targets.push(target_fn);
                }
            }
            OperandKind::IcU8 => {
                if (ins[off] as u16) >= meta.num_ics {
                    return Err(VerifyError::new("inst.ic", "IC slot out of bounds"));
                }
            }
            OperandKind::UpvalU8 => {
                if (ins[off] as u16) >= meta.num_upvalues {
                    return Err(VerifyError::new(
                        "inst.upval",
                        "upvalue index out of bounds",
                    ));
                }
            }
            OperandKind::Rel8 => {
                let rel = (ins[off] as i8) as isize;
                jumps.push((pc, rel));
            }
            OperandKind::Rel16 => {
                let rel = i16::from_le_bytes([ins[off], ins[off + 1]]) as isize;
                jumps.push((pc, rel));
            }
            OperandKind::Rel32 => {
                let rel = i32::from_le_bytes([ins[off], ins[off + 1], ins[off + 2], ins[off + 3]])
                    as isize;
                jumps.push((pc, rel));
            }
            OperandKind::U8
            | OperandKind::I8
            | OperandKind::U16
            | OperandKind::I16
            | OperandKind::I32 => {}
        }
    }
    if (spec.flags & SPEC_NEEDS_TYPES) != 0 {
        *needs_type_flags |= F1_NEEDS_TYPES;
        if op == Opcode::PutOwnBySlot {
            *needs_type_flags |= F1_PUT_OWN_BY_SLOT;
        }
    }
    if (spec.flags & SPEC_EXTRA_CHECK) != 0 {
        match op {
            Opcode::GetUpvals => {
                let dst = ins[1] as usize;
                let start = ins[2] as usize;
                let count = ins[3] as usize;
                if count == 0 || dst + count > nr {
                    return Err(VerifyError::new(
                        "inst.reg",
                        format!("fn {func_id} pc {pc}: GetUpvals dst range overflows num_regs {nr}"),
                    ));
                }
                if start + count > 255 || start + count > meta.num_upvalues as usize {
                    return Err(VerifyError::new(
                        "inst.upval",
                        format!("fn {func_id} pc {pc}: GetUpvals overflows num_upvalues"),
                    ));
                }
            }
            Opcode::JTypeOf | Opcode::JTypeOf8 => {
                let tag = ins[2] & !TYPEOF_TAG_NEGATE;
                if tag > TYPEOF_TAG_IS_OBJECT {
                    return Err(VerifyError::new(
                        "inst.imm",
                        format!("fn {func_id} pc {pc}: invalid JTypeOf tag {}", ins[2]),
                    ));
                }
            }
            Opcode::ThrowError | Opcode::ThrowError8 => {
                if ins[1] >= ERROR_KIND_COUNT {
                    return Err(VerifyError::new(
                        "inst.imm",
                        format!("fn {func_id} pc {pc}: invalid ThrowError kind {}", ins[1]),
                    ));
                }
            }
            Opcode::IterClose => {
                if ins[2] > 1 {
                    return Err(VerifyError::new(
                        "inst.imm",
                        format!("fn {func_id} pc {pc}: invalid IterClose flags {}", ins[2]),
                    ));
                }
            }
            Opcode::DefineOwn => {
                let flags = ins[4];
                if flags >= DEFINE_FLAGS_END || (flags & DEFINE_KIND_MASK) == 3 {
                    return Err(VerifyError::new(
                        "inst.imm",
                        format!("fn {func_id} pc {pc}: invalid DefineOwn flags {flags}"),
                    ));
                }
            }
            // @ref LLP 0015#6-phased-execution-plan — Pass-1 CallBuiltin (bid, argc) allowlist across all decoded instructions
            Opcode::CallBuiltin => {
                let bid = rd_u16(ins, 2);
                let argc = ins[5];
                if !is_allowed_call_builtin(bid, argc) {
                    return Err(VerifyError::new(
                        "inst.forbidden_builtin",
                        format!("fn {func_id} pc {pc}: forbidden CallBuiltin id {bid} argc {argc}"),
                    ));
                }
                if bid == 405 {
                    *needs_type_flags |= F1_NEEDS_TYPES;
                    *has_cap_resolve = true;
                }
            }
            _ => {}
        }
    }
    Ok(len)
}
