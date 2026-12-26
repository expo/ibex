use super::*;
use crate::format::{Emitter, ExceptionHandler, FuncBuild, ModuleBuilder};
use crate::opcode::Opcode;

fn fn_build(name_str: u32, num_regs: u16, num_upvalues: u16, code: Vec<u8>) -> FuncBuild {
    FuncBuild {
        name_str,
        num_regs,
        num_params: 0,
        num_ics: 0,
        num_upvalues,
        flags: 0,
        code,
        handlers: vec![],
    }
}

#[test]
fn handlers_are_verified_when_the_function_flag_is_clear() {
    // Crafted module: clear `has_exc` (bit 0x40 in SmallFuncMeta w0 byte 3) while keeping an
    // invalid mid-instruction handler in the `exc` table. Stage 2 must still validate handlers
    // from the table because runtime unwinding ignores `has_exc`.
    let mut e = Emitter::new();
    let hidden = [Opcode::LoadOne as u8, 1, Opcode::Ret as u8, 1];
    e.emit_u8_i32(Opcode::LoadI32, 0, i32::from_le_bytes(hidden));
    e.emit_u8(Opcode::Throw, 0);
    let code = e.finish();
    let end = code.len() as u32;

    let mut mb = ModuleBuilder::new();
    let name = mb.intern_string("main");
    let id = mb.add_function(FuncBuild {
        name_str: name,
        num_regs: 2,
        num_params: 0,
        num_ics: 0,
        num_upvalues: 0,
        flags: 0,
        code,
        handlers: vec![ExceptionHandler {
            try_start: 0,
            try_end: end,
            handler_pc: 2,
            exc_reg: 0,
            pad: 0,
        }],
    });
    mb.set_entry(u32::from(id));
    let mut bytes = mb.finish();
    let funcs_off = verify_module_header(&bytes).unwrap().header.funcs_off as usize;
    assert_ne!(bytes[funcs_off + 3] & 0x40, 0);
    bytes[funcs_off + 3] &= !0x40;

    let view = verify_module_header(&bytes).unwrap();
    assert_eq!(verify_function(&view, 0).unwrap_err().kind, "func.exc");
    let mut cache = VerifyCache::new(1);
    assert_eq!(verify_function_cached(&view, 0, &mut cache).unwrap_err().kind, "func.exc");
}

#[test]
fn rejects_out_of_bounds_handler_pc_without_panicking() {
    for bad_hp in [64u32, 1024, u32::MAX] {
        let mut e = Emitter::new();
        e.emit_u8(Opcode::LoadZero, 0);
        e.emit_u8(Opcode::Throw, 0);
        let code = e.finish();
        let end = code.len() as u32;

        let mut mb = ModuleBuilder::new();
        let name = mb.intern_string("oob_exc");
        let id = mb.add_function(FuncBuild {
            name_str: name,
            num_regs: 1,
            num_params: 0,
            num_ics: 0,
            num_upvalues: 0,
            flags: 0,
            code,
            handlers: vec![ExceptionHandler {
                try_start: 0,
                try_end: end,
                handler_pc: bad_hp,
                exc_reg: 0,
                pad: 0,
            }],
        });
        mb.set_entry(u32::from(id));
        let bytes = mb.finish();

        let view = verify_module_header(&bytes).unwrap();
        assert_eq!(verify_function(&view, 0).unwrap_err().kind, "func.exc");
        let mut cache = VerifyCache::new(1);
        assert_eq!(verify_function_cached(&view, 0, &mut cache).unwrap_err().kind, "func.exc");
    }
}

#[test]
fn cross_call_verified_child_certifies_parent_and_delays_uninit() {
    // Chain: root_a -> child (leaf, 1 upval), root_b -> parent (1 upval) -> child.
    // Verifying root_a certifies `child` (`verified_child(child) == true`).
    // Next, verifying root_b should certify `parent` via the cached `verified_child(child)` flag,
    // while an uninitialized parent still delays `inst.closure_uninit` until first entry.
    for uninit_parent in [false, true] {
        let mut mb = ModuleBuilder::new();
        let name = mb.intern_string("f");

        let mut e_child = Emitter::new();
        e_child.emit_u8_u8(Opcode::GetUpval, 0, 0);
        e_child.emit_u8_u8(Opcode::LoadCell, 1, 0);
        e_child.emit_u8(Opcode::Ret, 1);
        let child = mb.add_function(fn_build(name, 2, 1, e_child.finish()));

        let mut e_parent = Emitter::new();
        e_parent.emit_u8_u8(Opcode::GetUpval, 0, 0);
        if uninit_parent {
            e_parent.emit_u8_u16_u8(Opcode::NewClosure, 1, child, 1);
        } else {
            e_parent.emit_u8_u16_u8(Opcode::NewClosure1, 1, child, 0);
        }
        e_parent.emit_u8(Opcode::Ret, 1);
        let parent = mb.add_function(fn_build(name, 2, 1, e_parent.finish()));

        let mut e_root_a = Emitter::new();
        e_root_a.emit_u8(Opcode::LoadZero, 0);
        e_root_a.emit_u8_u8(Opcode::NewCell, 1, 0);
        e_root_a.emit_u8_u16_u8(Opcode::NewClosure1, 2, child, 1);
        e_root_a.emit_u8(Opcode::Ret, 2);
        let root_a = mb.add_function(fn_build(name, 3, 0, e_root_a.finish()));

        let mut e_root_b = Emitter::new();
        e_root_b.emit_u8(Opcode::LoadZero, 0);
        e_root_b.emit_u8_u8(Opcode::NewCell, 1, 0);
        if uninit_parent {
            e_root_b.emit_u8_u16_u8(Opcode::NewClosure, 2, parent, 1);
            e_root_b.emit_u8_u8_u8(Opcode::SetClosureUpval, 2, 0, 1);
        } else {
            e_root_b.emit_u8_u16_u8(Opcode::NewClosure1, 2, parent, 1);
        }
        e_root_b.emit_u8(Opcode::Ret, 2);
        let root_b = mb.add_function(fn_build(name, 3, 0, e_root_b.finish()));

        mb.set_entry(u32::from(root_a));
        let bytes = mb.finish();
        let view = verify_module_header(&bytes).unwrap();
        let mut cache = VerifyCache::new(4);

        verify_function_cached(&view, u32::from(root_a), &mut cache).unwrap();
        assert!(cache.verified_child(u32::from(child)));

        verify_function_cached(&view, u32::from(root_b), &mut cache).unwrap();
        if uninit_parent {
            assert!(!cache.verified_child(u32::from(parent)));
            let err = verify_function_cached(&view, u32::from(parent), &mut cache).unwrap_err();
            assert_eq!(err.kind, "inst.closure_uninit");
        } else {
            assert!(cache.verified_child(u32::from(parent)));
        }
    }
}

#[test]
fn new_closure0_fast_path_rejects_upvalues_and_runs_pass4_when_needed() {
    // 1. Standalone NewClosure0 / NewClosure0_8 targeting 0-upvalue leaf takes FastLeaf path.
    {
        let mut mb = ModuleBuilder::new();
        let name = mb.intern_string("nc0");
        let mut leaf = Emitter::new();
        leaf.emit0(Opcode::RetUndef);
        let leaf_id = mb.add_function(fn_build(name, 1, 0, leaf.finish()));

        let mut e = Emitter::new();
        e.emit_u8_u16(Opcode::NewClosure0, 0, leaf_id);
        e.emit_u8_u8(Opcode::NewClosure0_8, 1, leaf_id as u8);
        e.emit_u8(Opcode::Ret, 1);
        let entry = mb.add_function(fn_build(name, 2, 0, e.finish()));
        mb.set_entry(u32::from(entry));
        let bytes = mb.finish();
        let view = verify_module_header(&bytes).unwrap();
        assert!(matches!(
            verify_function_structure_opt(&view, u32::from(entry)).unwrap(),
            StructureResult::FastLeaf { num_upvalues: 0, .. }
        ));
        verify_function(&view, u32::from(entry)).unwrap();
    }

    // 2. NewClosure0 targeting a function with num_upvalues > 0 is rejected in Pass 1.
    {
        let mut mb = ModuleBuilder::new();
        let name = mb.intern_string("bad_nc0");
        let mut child = Emitter::new();
        child.emit0(Opcode::RetUndef);
        let child_id = mb.add_function(fn_build(name, 1, 1, child.finish()));

        let mut e = Emitter::new();
        e.emit_u8_u16(Opcode::NewClosure0, 0, child_id);
        e.emit_u8(Opcode::Ret, 0);
        let entry = mb.add_function(fn_build(name, 1, 0, e.finish()));
        mb.set_entry(u32::from(entry));
        let bytes = mb.finish();
        let view = verify_module_header(&bytes).unwrap();
        assert_eq!(verify_function(&view, u32::from(entry)).unwrap_err().kind, "inst.upval");
    }

    // 3. NewClosure0 paired with SetClosureUpval still triggers Pass 4 and is rejected.
    {
        let mut mb = ModuleBuilder::new();
        let name = mb.intern_string("nc0_set");
        let mut leaf = Emitter::new();
        leaf.emit0(Opcode::RetUndef);
        let leaf_id = mb.add_function(fn_build(name, 1, 0, leaf.finish()));

        let mut e = Emitter::new();
        e.emit_u8_u16(Opcode::NewClosure0, 0, leaf_id);
        e.emit_u8(Opcode::LoadZero, 1);
        e.emit_u8_u8_u8(Opcode::SetClosureUpval, 0, 0, 1);
        e.emit_u8(Opcode::Ret, 0);
        let entry = mb.add_function(fn_build(name, 2, 0, e.finish()));
        mb.set_entry(u32::from(entry));
        let bytes = mb.finish();
        let view = verify_module_header(&bytes).unwrap();
        assert!(matches!(
            verify_function_structure_opt(&view, u32::from(entry)).unwrap(),
            StructureResult::NeedsTypes(_)
        ));
        assert_eq!(verify_function(&view, u32::from(entry)).unwrap_err().kind, "inst.upval");
    }
}

#[test]
fn single_block_pass4_handles_cells_without_leader_storage() {
    // Valid single-block cell read/write (no jumps, no handlers).
    {
        let mut e = Emitter::new();
        e.emit_u8(Opcode::LoadZero, 0);
        e.emit_u8_u8(Opcode::NewCell, 1, 0);
        e.emit_u8_u8(Opcode::StoreCell, 1, 0);
        e.emit_u8_u8(Opcode::LoadCell, 2, 1);
        e.emit_u8(Opcode::Ret, 2);
        let bytes = super::build_single_fn(3, 0, e.finish());
        let view = verify_module_header(&bytes).unwrap();
        let decoded = verify_function_structure(&view, 0).unwrap();
        assert!(decoded.meta.needs_type_analysis);
        assert!(decoded.leader_id.is_empty());
        verify_function(&view, 0).unwrap();
    }

    // Invalid single-block cell escape must still be rejected.
    {
        let mut e = Emitter::new();
        e.emit_u8(Opcode::LoadZero, 0);
        e.emit_u8_u8(Opcode::NewCell, 1, 0);
        e.emit_u8(Opcode::Ret, 1);
        let bytes = super::build_single_fn(2, 0, e.finish());
        let view = verify_module_header(&bytes).unwrap();
        assert_eq!(verify_function(&view, 0).unwrap_err().kind, "inst.cell_escape");
    }
}

#[test]
fn thread_local_scratch_trims_oversized_capacity_on_exit() {
    // Emit >4,096 instructions so `STRUCT_SCRATCH.inst_pcs` grows past STRUCT_INST_PCS_CAP_LIMIT,
    // then verify the RAII guard trims it back to 0 capacity on exit.
    let mut e = Emitter::new();
    for _ in 0..4_500 {
        e.emit_u8(Opcode::LoadZero, 0);
    }
    e.emit_u8(Opcode::Ret, 0);
    let bytes = super::build_single_fn(1, 0, e.finish());
    let view = verify_module_header(&bytes).unwrap();
    verify_function(&view, 0).unwrap();
    STRUCT_SCRATCH.with(|cell| {
        let s = cell.borrow();
        assert!(
            s.inst_pcs.capacity() <= STRUCT_INST_PCS_CAP_LIMIT,
            "oversized inst_pcs capacity {} was not trimmed",
            s.inst_pcs.capacity()
        );
    });
}

#[test]
fn in_place_leaf_replay_preserves_canonical_error_precedence() {
    // fn 0 (root) creates fn 1 (valid leaf demanding cell upval 0) and fn 2 (non-leaf
    // creating fn 1 with a JS value and also escaping a raw cell). In canonical reverse-fn_id
    // worklist order, fn 2 runs before fn 1 has demands, so fn 2 fails with `inst.cell_escape`
    // rather than `inst.cell_type`. The in-place fast path must replay canonical order on error.
    let mut e0 = Emitter::new();
    e0.emit_u8(Opcode::LoadZero, 0);
    e0.emit_u8_u8(Opcode::NewCell, 1, 0);
    e0.emit_u8_u16_u8(Opcode::NewClosure1, 2, 1, 1);
    e0.emit_u8_u16_u8(Opcode::NewClosure1, 3, 2, 0);
    e0.emit_u8(Opcode::Ret, 3);

    // fn 1: leaf child demanding cell at upval 0
    let mut e1 = Emitter::new();
    e1.emit_u8_u8(Opcode::GetUpval, 0, 0);
    e1.emit_u8_u8(Opcode::LoadCell, 1, 0);
    e1.emit_u8(Opcode::Ret, 1);

    // fn 2: higher fn_id than fn 1; passes a non-cell into fn 1's upval 0, then escapes a cell.
    let mut e2 = Emitter::new();
    e2.emit_u8(Opcode::LoadZero, 0);
    e2.emit_u8_u16_u8(Opcode::NewClosure1, 1, 1, 0);
    e2.emit_u8_u8(Opcode::NewCell, 2, 0);
    e2.emit_u8(Opcode::Ret, 2);

    let mut b = ModuleBuilder::new();
    let n0 = b.intern_string("root");
    let n1 = b.intern_string("leaf");
    let n2 = b.intern_string("sibling");
    let f0 = u32::from(b.add_function(fn_build(n0, 4, 0, e0.finish())));
    b.add_function(fn_build(n1, 2, 1, e1.finish()));
    b.add_function(fn_build(n2, 3, 1, e2.finish()));
    b.set_entry(f0);
    let bytes = b.finish();
    let view = verify_module_header(&bytes).unwrap();

    let err_stateless = verify_function(&view, f0).unwrap_err();
    assert_eq!(err_stateless.kind, "inst.cell_escape");

    let mut cache = VerifyCache::new(3);
    let err_cached = verify_function_cached(&view, f0, &mut cache).unwrap_err();
    assert_eq!(err_cached.kind, "inst.cell_escape");
    assert!(!cache.verified_child(1));
    assert!(!cache.verified_child(2));
}

#[test]
fn verify_cache_compact_and_wide_upvalue_demands_roundtrip() {
    let mut cache = VerifyCache::new(4);
    let mut lo = UpvalDemands::default();
    lo.cell.set(0);
    lo.cell.set(31);
    lo.value.set(5);
    cache.set(1, lo, true);
    assert!(cache.wide.is_none());
    assert_eq!(cache.get(1), Some(lo));
    assert!(cache.verified_child(1));

    let mut hi = UpvalDemands::default();
    hi.cell.set(32);
    hi.cell.set(200);
    hi.value.set(127);
    cache.set(2, hi, false);
    assert!(cache.wide.is_some());
    assert_eq!(cache.get(2), Some(hi));
    assert!(!cache.verified_child(2));

    cache.set(2, hi, true);
    assert_eq!(cache.get(2), Some(hi));
    assert!(cache.verified_child(2));
}

#[test]
fn fast_pass1_and_pass4_meta_match_opcode_specs() {
    use super::super::verify_specs::{
        F1_NEEDS_TYPES, F1_PUT_OWN_BY_SLOT, F1_SPECIAL, F1_TERMINATOR, FAST_PASS1, LIM_ARR_TMPL,
        LIM_CONST, LIM_IC, LIM_NONE, LIM_OBJ_TMPL, LIM_REG, LIM_STR, LIM_UPVAL, PASS4_META,
        SPEC_NEEDS_TYPES,
    };
    use crate::spec::{OperandKind, spec_for_byte};

    for byte in 0..=255u8 {
        let fs = FAST_PASS1[byte as usize];
        let p4 = PASS4_META[byte as usize];
        let Some(spec) = spec_for_byte(byte) else {
            assert_eq!(fs.byte_len, 0, "invalid byte {byte:#04x}");
            assert_ne!(fs.flags & F1_SPECIAL, 0);
            assert_eq!(p4.byte_len, 0);
            continue;
        };
        let plan = verify_spec(byte).unwrap();
        assert_eq!(fs.byte_len, spec.byte_len);
        assert_eq!(p4.byte_len, spec.byte_len);
        assert_eq!(p4.op, spec.op);
        assert_eq!((fs.flags & F1_TERMINATOR) != 0, spec.op.is_terminator());
        assert_eq!(
            (fs.flags & F1_NEEDS_TYPES) != 0,
            (plan.flags & SPEC_NEEDS_TYPES) != 0
        );
        assert_eq!(
            (fs.flags & F1_PUT_OWN_BY_SLOT) != 0,
            spec.op == Opcode::PutOwnBySlot
        );
        if (fs.flags & F1_SPECIAL) == 0 {
            assert!(spec.byte_len <= 6);
            let u16_off = fs.offs & 7;
            let u8_off = (fs.offs >> 4) & 7;
            for opnd in spec.operands {
                let expected = match opnd.kind {
                    OperandKind::U8
                    | OperandKind::I8
                    | OperandKind::U16
                    | OperandKind::I16
                    | OperandKind::I32 => continue,
                    OperandKind::RegDst
                    | OperandKind::RegSrc
                    | OperandKind::RegInOut
                    | OperandKind::RegCell
                    | OperandKind::RegClosure => (1u8, LIM_REG),
                    OperandKind::StrU8 | OperandKind::AtomU8 => (1, LIM_STR),
                    OperandKind::IcU8 => (1, LIM_IC),
                    OperandKind::UpvalU8 => (1, LIM_UPVAL),
                    OperandKind::ObjTmplU8 => (1, LIM_OBJ_TMPL),
                    OperandKind::ArrTmplU8 => (1, LIM_ARR_TMPL),
                    OperandKind::ConstU16 => (2, LIM_CONST),
                    OperandKind::StrU16 | OperandKind::AtomU16 => (2, LIM_STR),
                    OperandKind::ObjTmplU16 => (2, LIM_OBJ_TMPL),
                    OperandKind::ArrTmplU16 => (2, LIM_ARR_TMPL),
                    other => panic!("unexpected special operand {other:?} in fast opcode {:?}", spec.op),
                };
                if expected.0 == 1 {
                    let got = match opnd.byte_offset {
                        1 => fs.lim1,
                        2 => fs.lim2,
                        3 => fs.lim3,
                        off if off == u8_off => fs.u8_lim,
                        off => panic!("unmapped u8 operand at off {off} for {:?}", spec.op),
                    };
                    assert_eq!(got, expected.1, "opcode {:?} off {}", spec.op, opnd.byte_offset);
                } else {
                    assert_eq!(u16_off, opnd.byte_offset, "opcode {:?}", spec.op);
                    assert_eq!(fs.u16_lim, expected.1, "opcode {:?}", spec.op);
                    assert_ne!(fs.u16_lim, LIM_NONE);
                }
            }
        }
    }
}

#[test]
fn verify_module_all_matches_forward_on_dag_cycles_wide_upvals_and_wide_regs() {
    // 1. Valid module combining:
    //    - fn 0 (entry, >64 regs, multi-block join, creates closures for fn 1, fn 2, fn 3)
    //    - fn 1 & fn 2 (mutually recursive closures, exercising non-DAG fallback)
    //    - fn 3 (35 upvalues, exercising `TAG_WIDE` closure and wide `VerifyCache` demands)
    //    - fn 4 (leaf with `PutOwnBySlot` and exception handler)
    let mut e0 = Emitter::new();
    e0.emit_u8(Opcode::LoadZero, 0);
    e0.emit_u8_u8(Opcode::NewCell, 1, 0);
    e0.emit_u8_u8(Opcode::NewCell, 66, 0); // >64 register index exercises wide RegMasks
    // Conditional branch to create a multi-block >64-register CFG join
    let (j_start, j_patch) = e0.emit_jcond1(Opcode::JFalse, 0);
    e0.emit_u8_u8(Opcode::Mov, 67, 66);
    let (end_start, end_patch) = e0.emit_jmp(Opcode::Jmp);
    let else_pc = e0.pos();
    e0.patch_i16(j_start, j_patch, else_pc);
    e0.emit_u8_u8(Opcode::Mov, 67, 1);
    let merge_pc = e0.pos();
    e0.patch_i16(end_start, end_patch, merge_pc);
    e0.emit_u8_u8(Opcode::LoadCell, 2, 67);
    // Mutual cycle closures fn 1 and fn 2
    e0.emit_u8_u16_u8(Opcode::NewClosure1, 3, 1, 1);
    e0.emit_u8_u16_u8(Opcode::NewClosure1, 4, 2, 1);
    // Wide 35-upvalue closure fn 3 (upval 34 demanded as cell, upval 0 demanded as value)
    e0.emit_u8_u16_u8(Opcode::NewClosure, 5, 3, 35);
    e0.emit_u8_u8_u8(Opcode::SetClosureUpval, 5, 0, 2);
    e0.emit_u8_u8_u8(Opcode::SetClosureUpval, 5, 34, 1);
    e0.emit_u8(Opcode::Ret, 5);

    // fn 1: captures cell uv0 and references fn 2 (higher fn_id)
    let mut e1 = Emitter::new();
    e1.emit_u8_u8(Opcode::GetUpval, 0, 0);
    e1.emit_u8_u16_u8(Opcode::NewClosure1, 1, 2, 0);
    e1.emit_u8_u8(Opcode::LoadCell, 2, 0);
    e1.emit_u8(Opcode::Ret, 1);

    // fn 2: captures cell uv0 and references fn 1 (lower fn_id, forming a cycle)
    let mut e2 = Emitter::new();
    e2.emit_u8_u8(Opcode::GetUpval, 0, 0);
    e2.emit_u8_u16_u8(Opcode::NewClosure1, 1, 1, 0);
    e2.emit_u8(Opcode::Ret, 1);

    // fn 3: 35 upvalues; uv0 used as JS value, uv34 used as cell
    let mut e3 = Emitter::new();
    e3.emit_u8_u8(Opcode::GetUpval, 0, 0);
    e3.emit_u8_u8(Opcode::GetUpval, 1, 34);
    e3.emit_u8_u8(Opcode::LoadCell, 2, 1);
    e3.emit_u8_u8_u8(Opcode::Add, 3, 0, 2);
    e3.emit_u8(Opcode::Ret, 3);

    // fn 4: PutOwnBySlot + exception handler
    let mut e4 = Emitter::new();
    let try_start = e4.pos() as u32;
    e4.emit_u8_u8(Opcode::NewObject, 0, 1);
    e4.emit_u8(Opcode::LoadOne, 1);
    e4.emit_u8_u8_u8(Opcode::PutOwnBySlot, 0, 0, 1);
    let try_end = e4.pos() as u32;
    e4.emit_u8(Opcode::Ret, 0);
    let handler_pc = e4.pos() as u32;
    e4.emit_u8(Opcode::Ret, 2);

    let mut b = ModuleBuilder::new();
    let n0 = b.intern_string("entry");
    let n1 = b.intern_string("cycA");
    let n2 = b.intern_string("cycB");
    let n3 = b.intern_string("wideUv");
    let n4 = b.intern_string("objExc");
    let f0 = u32::from(b.add_function(fn_build(n0, 70, 0, e0.finish())));
    b.add_function(fn_build(n1, 4, 1, e1.finish()));
    b.add_function(fn_build(n2, 3, 1, e2.finish()));
    b.add_function(fn_build(n3, 4, 35, e3.finish()));
    b.add_function(FuncBuild {
        name_str: n4,
        num_regs: 3,
        num_params: 0,
        num_ics: 0,
        num_upvalues: 0,
        flags: 0,
        code: e4.finish(),
        handlers: vec![ExceptionHandler {
            try_start,
            try_end,
            handler_pc,
            exc_reg: 2,
            pad: 0,
        }],
    });
    b.set_entry(f0);
    let bytes = b.finish();
    let view = verify_module_header(&bytes).unwrap();
    assert_eq!(
        super::super::verify_module::verify_module_all_reverse(&view),
        super::super::verify_module::ReverseOutcome::Verified
    );
    verify_module_all(&view).unwrap();
    let mut cache = VerifyCache::new(5);
    for id in 0..5 {
        verify_function_cached(&view, id, &mut cache).unwrap();
    }
}

#[test]
fn verify_module_all_preserves_forward_first_error_and_cleared_exc_flag() {
    // Multi-error module: fn 0 has `inst.reg` (padded with three `LoadZero` instructions so
    // `pc + 6 <= code_len` exercises `FAST_PASS1`), fn 1 has `inst.cell_escape`.
    // Even though `verify_module_all` walks in reverse fn_id order, it must replay
    // forward and report fn 0's `inst.reg` error.
    let mut bad0 = Emitter::new();
    bad0.emit_u8(Opcode::Ret, 5); // reg 5 >= num_regs 2
    for _ in 0..3 {
        bad0.emit_u8(Opcode::LoadZero, 0);
    }

    let mut bad1 = Emitter::new();
    bad1.emit_u8(Opcode::LoadZero, 0);
    bad1.emit_u8_u8(Opcode::NewCell, 1, 0);
    bad1.emit_u8(Opcode::Ret, 1); // cell escape

    let mut b = ModuleBuilder::new();
    let n0 = b.intern_string("bad0");
    let n1 = b.intern_string("bad1");
    let f0 = u32::from(b.add_function(fn_build(n0, 2, 0, bad0.finish())));
    b.add_function(fn_build(n1, 2, 0, bad1.finish()));
    b.set_entry(f0);
    let bytes = b.finish();
    let view = verify_module_header(&bytes).unwrap();
    assert_eq!(
        super::super::verify_module::verify_module_all_reverse(&view),
        super::super::verify_module::ReverseOutcome::Rejected
    );
    let err_all = verify_module_all(&view).unwrap_err();
    let err_fwd = verify_function(&view, 0).unwrap_err();
    assert_eq!(err_all.kind, "inst.reg");
    assert_eq!(err_all, err_fwd);

    // Cleared `has_exc` flag bit with invalid handler must also fail under `verify_module_all`.
    let mut e = Emitter::new();
    let hidden = [Opcode::LoadOne as u8, 1, Opcode::Ret as u8, 1];
    e.emit_u8_i32(Opcode::LoadI32, 0, i32::from_le_bytes(hidden));
    e.emit_u8(Opcode::Throw, 0);
    let code = e.finish();
    let end = code.len() as u32;
    let mut mb = ModuleBuilder::new();
    let name = mb.intern_string("main");
    let id = mb.add_function(FuncBuild {
        name_str: name,
        num_regs: 2,
        num_params: 0,
        num_ics: 0,
        num_upvalues: 0,
        flags: 0,
        code,
        handlers: vec![ExceptionHandler {
            try_start: 0,
            try_end: end,
            handler_pc: 2,
            exc_reg: 0,
            pad: 0,
        }],
    });
    mb.set_entry(u32::from(id));
    let mut exc_bytes = mb.finish();
    let funcs_off = verify_module_header(&exc_bytes).unwrap().header.funcs_off as usize;
    exc_bytes[funcs_off + 3] &= !0x40;
    let exc_view = verify_module_header(&exc_bytes).unwrap();
    assert_eq!(verify_module_all(&exc_view).unwrap_err().kind, "func.exc");
}

#[test]
fn verify_module_all_exc_cursor_skips_verified_child_and_mixed_handlers() {
    // fn 2 (highest id, verified first in reverse order) captures fn 0 (lower id, with a
    // handler), causing `verify_heap_operands_with_scratch` to verify fn 0 early and mark
    // `verified_child(0) = true`. Later in the reverse walk, fn 1 has no handlers, and when
    // the walk reaches fn 0, `cache.verified_child(0)` is true so `exc_cursor.skip_desc(0)`
    // must consume fn 0's exception directory entry and leave the cursor exhausted.
    let mut e0 = Emitter::new();
    let ts0 = e0.pos() as u32;
    e0.emit_u8_u8(Opcode::GetUpval, 0, 0);
    e0.emit_u8_u8(Opcode::LoadCell, 1, 0);
    let te0 = e0.pos() as u32;
    e0.emit_u8(Opcode::Ret, 1);
    let hp0 = e0.pos() as u32;
    e0.emit_u8(Opcode::Ret, 2);

    let mut e1 = Emitter::new();
    e1.emit_u8(Opcode::LoadOne, 0);
    e1.emit_u8(Opcode::Ret, 0);

    let mut e2 = Emitter::new();
    let ts2 = e2.pos() as u32;
    e2.emit_u8(Opcode::LoadZero, 0);
    e2.emit_u8_u8(Opcode::NewCell, 1, 0);
    e2.emit_u8_u16_u8(Opcode::NewClosure1, 2, 0, 1);
    let te2 = e2.pos() as u32;
    e2.emit_u8(Opcode::Ret, 2);
    let hp2 = e2.pos() as u32;
    e2.emit_u8(Opcode::Ret, 3);

    let mut b = ModuleBuilder::new();
    let n0 = b.intern_string("child_with_exc");
    let n1 = b.intern_string("mid_no_exc");
    let n2 = b.intern_string("parent_with_exc");
    b.add_function(FuncBuild {
        name_str: n0,
        num_regs: 3,
        num_params: 0,
        num_ics: 0,
        num_upvalues: 1,
        flags: 0,
        code: e0.finish(),
        handlers: vec![ExceptionHandler {
            try_start: ts0,
            try_end: te0,
            handler_pc: hp0,
            exc_reg: 2,
            pad: 0,
        }],
    });
    b.add_function(fn_build(n1, 1, 0, e1.finish()));
    let f2 = u32::from(b.add_function(FuncBuild {
        name_str: n2,
        num_regs: 4,
        num_params: 0,
        num_ics: 0,
        num_upvalues: 0,
        flags: 0,
        code: e2.finish(),
        handlers: vec![ExceptionHandler {
            try_start: ts2,
            try_end: te2,
            handler_pc: hp2,
            exc_reg: 3,
            pad: 0,
        }],
    }));
    b.set_entry(f2);
    let bytes = b.finish();
    let view = verify_module_header(&bytes).unwrap();
    assert_eq!(
        super::super::verify_module::verify_module_all_reverse(&view),
        super::super::verify_module::ReverseOutcome::Verified
    );
    verify_module_all(&view).unwrap();

    // Unsorted exception directory on a `ModuleView` bypassing Stage 1 (`[0, 2, 1]`):
    // `decode_desc_into` hits `next_fid > func_id` on fn 0 and must yield `CursorFallback`
    // (not `Rejected`), so `verify_module_all` falls back to forward verification without
    // triggering the `debug_assert!(res.is_err())`.
    let mut ub = ModuleBuilder::new();
    for i in 0..3u32 {
        let name = ub.intern_string(&format!("exc_fn_{i}"));
        let mut e = Emitter::new();
        let ts = e.pos() as u32;
        e.emit_u8(Opcode::LoadOne, 0);
        let te = e.pos() as u32;
        e.emit_u8(Opcode::Ret, 0);
        let hp = e.pos() as u32;
        e.emit_u8(Opcode::Ret, 1);
        ub.add_function(FuncBuild {
            name_str: name,
            num_regs: 2,
            num_params: 0,
            num_ics: 0,
            num_upvalues: 0,
            flags: 0,
            code: e.finish(),
            handlers: vec![ExceptionHandler {
                try_start: ts,
                try_end: te,
                handler_pc: hp,
                exc_reg: 1,
                pad: 0,
            }],
        });
    }
    ub.set_entry(0);
    let mut unsorted_bytes = ub.finish();
    let hdr = verify_module_header(&unsorted_bytes).unwrap().header;
    let dir_off = hdr.exc_off as usize + 8;
    let mut e1_bytes = [0u8; 8];
    let mut e2_bytes = [0u8; 8];
    e1_bytes.copy_from_slice(&unsorted_bytes[dir_off + 8..dir_off + 16]);
    e2_bytes.copy_from_slice(&unsorted_bytes[dir_off + 16..dir_off + 24]);
    unsorted_bytes[dir_off + 8..dir_off + 16].copy_from_slice(&e2_bytes);
    unsorted_bytes[dir_off + 16..dir_off + 24].copy_from_slice(&e1_bytes);
    let unsorted_view = ModuleView {
        header: hdr,
        bytes: &unsorted_bytes,
    };
    assert_eq!(
        super::super::verify_module::verify_module_all_reverse(&unsorted_view),
        super::super::verify_module::ReverseOutcome::CursorFallback
    );
    verify_module_all(&unsorted_view).unwrap();
}

#[test]
fn fast_reg_type_roundtrip_wide_dedup_and_verify_core_parity() {
    use super::super::verify_types::DemandMap;
    use super::super::verify_types::state::{FastRegType, OperandChecks, WideTypePool};

    let mut wide = WideTypePool::default();
    let mut m31 = UpvalMask::EMPTY;
    m31.set(31);
    let mut m32 = UpvalMask::EMPTY;
    m32.set(32);
    let mut m63 = UpvalMask::EMPTY;
    m63.set(63);
    let mut m64 = UpvalMask::EMPTY;
    m64.set(64);
    let mut m255 = UpvalMask::EMPTY;
    m255.set(255);

    let boundary_types = [
        RegType::Any,
        RegType::Object,
        RegType::ConstStr(0),
        RegType::ConstStr(u32::MAX),
        RegType::Cell,
        RegType::Conflict,
        RegType::UninitClosure,
        RegType::Upval(0),
        RegType::Upval(31),
        RegType::Upval(32),
        RegType::Upval(63),
        RegType::Upval(64),
        RegType::Upval(255),
        RegType::MaybeUpvals(m31),
        RegType::MaybeUpvals(m32),
        RegType::MaybeUpvals(m63),
        RegType::MaybeUpvals(m64),
        RegType::MaybeUpvals(m255),
        RegType::Closure { fn_id: 0, nuv: 32, cell_init: m31 },
        RegType::Closure { fn_id: 65535, nuv: 32, cell_init: m31 },
        RegType::Closure { fn_id: 65536, nuv: 1, cell_init: UpvalMask::EMPTY },
        RegType::Closure { fn_id: 1, nuv: 33, cell_init: m32 },
    ];
    for &rt in &boundary_types {
        let fast = FastRegType::from_reg_type(rt, &mut wide);
        assert_eq!(fast.to_reg_type(&wide), rt);
    }
    // Re-encoding small wide sets (<= RECENT) deduplicates in the recent window without indexing.
    let wide_len_after_first = wide.len();
    assert!(wide_len_after_first > 0);
    assert!(!wide.is_indexed());
    for &rt in &boundary_types {
        let fast = FastRegType::from_reg_type(rt, &mut wide);
        assert_eq!(fast.to_reg_type(&wide), rt);
    }
    assert_eq!(wide.len(), wide_len_after_first);
    assert!(!wide.is_indexed());

    // Repeated wide sets larger than `WideTypePool::RECENT` promote to the hash index at
    // `INDEX_THRESHOLD` and stop growing past `INDEX_THRESHOLD + distinct_types`.
    let mut big_pool = WideTypePool::default();
    let distinct_wide: Vec<RegType> = (0..(WideTypePool::RECENT + 12))
        .map(|i| RegType::Closure {
            fn_id: 65_536 + i as u32,
            nuv: 1,
            cell_init: UpvalMask::EMPTY,
        })
        .collect();
    let rounds = (WideTypePool::INDEX_THRESHOLD / distinct_wide.len()) + 5;
    for _ in 0..rounds {
        for &rt in &distinct_wide {
            let fast = FastRegType::from_reg_type(rt, &mut big_pool);
            assert_eq!(fast.to_reg_type(&big_pool), rt);
        }
    }
    assert!(big_pool.is_indexed());
    assert!(big_pool.len() <= WideTypePool::INDEX_THRESHOLD + distinct_wide.len());
    let len_after_promote = big_pool.len();
    for _ in 0..5 {
        for &rt in &distinct_wide {
            let fast = FastRegType::from_reg_type(rt, &mut big_pool);
            assert_eq!(fast.to_reg_type(&big_pool), rt);
        }
    }
    assert_eq!(big_pool.len(), len_after_promote);
    big_pool.clear();
    assert_eq!(big_pool.len(), 0);
    assert!(!big_pool.is_indexed());

    // Reuse after `clear()` must not see stale index entries. Reverse order moves every type
    // to a new position so any retained index entry would fail the round-trip assertion.
    for _ in 0..rounds {
        for &rt in distinct_wide.iter().rev() {
            let fast = FastRegType::from_reg_type(rt, &mut big_pool);
            assert_eq!(fast.to_reg_type(&big_pool), rt);
        }
    }
    assert!(big_pool.is_indexed());
    assert!(big_pool.len() <= WideTypePool::INDEX_THRESHOLD + distinct_wide.len());

    // Exhaustive `js` and `cell` parity against `verify_core` across boundary upvalues
    // for both `enforce_complete = false` and `enforce_complete = true`.
    let mut cache = VerifyCache::new(4);
    let mut req_demands = UpvalDemands::EMPTY;
    req_demands.cell.set(0);
    cache.set(2, req_demands, true);
    let check_types = [
        RegType::Any,
        RegType::Object,
        RegType::ConstStr(7),
        RegType::Cell,
        RegType::Conflict,
        RegType::UninitClosure,
        RegType::Upval(0),
        RegType::Upval(31),
        RegType::Upval(32),
        RegType::Upval(63),
        RegType::Upval(64),
        RegType::Upval(255),
        RegType::MaybeUpvals(m31),
        RegType::MaybeUpvals(m64),
        RegType::Closure { fn_id: 2, nuv: 1, cell_init: UpvalMask::EMPTY },
        RegType::Closure { fn_id: 2, nuv: 1, cell_init: UpvalMask::EMPTY.with_bit(0) },
        RegType::Closure { fn_id: 2, nuv: 33, cell_init: UpvalMask::EMPTY },
    ];
    let demand_states = [
        UpvalDemands::EMPTY,
        UpvalDemands { cell: m31.bitor(m64).with_bit(0), value: UpvalMask::EMPTY },
        UpvalDemands { cell: UpvalMask::EMPTY, value: m31.bitor(m64).with_bit(0) },
    ];
    for enforce_complete in [false, true] {
        let checks = OperandChecks {
            func_id: 0,
            child_demands: DemandMap::with_cache(&cache),
            enforce_complete,
        };
        for &rt in &check_types {
            let fast = FastRegType::from_reg_type(rt, &mut wide);
            for &init_d in &demand_states {
                let mut d_fast = init_d;
                let got_js = checks.js(0, fast, &wide, &mut d_fast);
                let closure_init = match rt {
                    RegType::Closure { fn_id, cell_init, .. } => {
                        super::super::verify_types::is_closure_initialized(
                            fn_id,
                            cell_init,
                            checks.child_demands,
                        )
                    }
                    _ => true,
                };
                let core_js =
                    check_js_val_operand_kind(rt, init_d.cell, enforce_complete, closure_init);
                let mut d_core = init_d;
                let expected_js_ok = match core_js {
                    JsValCheckResult::Ok => true,
                    JsValCheckResult::DemandUpvalValue(u) => {
                        d_core.value.set(u);
                        true
                    }
                    JsValCheckResult::DemandUpvalValues(m) => {
                        d_core.value = d_core.value.bitor(m);
                        true
                    }
                    _ => false,
                };
                assert_eq!(
                    got_js.is_ok(),
                    expected_js_ok,
                    "js mismatch on {rt:?} (enforce_complete={enforce_complete})"
                );
                if expected_js_ok {
                    assert_eq!(
                        d_fast, d_core,
                        "js demands mismatch on {rt:?} (enforce_complete={enforce_complete})"
                    );
                }

                let mut d_cell_fast = init_d;
                let got_cell = checks.cell(0, fast, &wide, &mut d_cell_fast);
                let core_cell = check_cell_operand_kind(rt, init_d.value);
                let mut d_cell_core = init_d;
                let expected_cell_ok = match core_cell {
                    CellCheckResult::OkCell => true,
                    CellCheckResult::DemandUpvalCell(u) => {
                        d_cell_core.cell.set(u);
                        true
                    }
                    _ => false,
                };
                assert_eq!(got_cell.is_ok(), expected_cell_ok, "cell mismatch on {rt:?}");
                if expected_cell_ok {
                    assert_eq!(d_cell_fast, d_cell_core, "cell demands mismatch on {rt:?}");
                }
            }
        }
    }
}

#[test]
fn verify_module_all_scales_linearly_on_many_wide_closures() {
    // Regression test for quadratic `wide_types` interning:
    // one outer function builds `NUM_CLOSURES` distinct 40-upvalue closures (initializing all
    // 40 cell slots on each -> `NUM_CLOSURES * 41` distinct wide types), followed in reverse
    // `fn_id` order by `SMALL_FUNCS` small functions that each spill one wide closure.
    #[cfg(miri)]
    const NUM_CLOSURES: usize = 16;
    #[cfg(not(miri))]
    const NUM_CLOSURES: usize = 2_000;
    #[cfg(miri)]
    const SMALL_FUNCS: usize = 4;
    #[cfg(not(miri))]
    const SMALL_FUNCS: usize = 200;
    const NUV: u8 = 40;

    let mut b = ModuleBuilder::new();
    let small_name = b.intern_string("small_wide");
    let outer_name = b.intern_string("many_wide_outer");
    let child_name = b.intern_string("wide_child");

    let first_child_id = (SMALL_FUNCS + 1) as u16;
    for _ in 0..SMALL_FUNCS {
        let mut e = Emitter::new();
        e.emit_u8(Opcode::LoadZero, 0);
        e.emit_u8_u8(Opcode::NewCell, 1, 0);
        e.emit_u8_u16_u8(Opcode::NewClosure, 2, first_child_id, NUV);
        e.emit_u8_u8_u8(Opcode::SetClosureUpval, 2, 0, 1);
        e.emit_u8_u8_u8(Opcode::SetClosureUpval, 2, NUV - 1, 1);
        e.emit_u8(Opcode::Ret, 2);
        b.add_function(fn_build(small_name, 3, 0, e.finish()));
    }

    let mut outer = Emitter::new();
    outer.emit_u8(Opcode::LoadZero, 0);
    outer.emit_u8_u8(Opcode::NewCell, 1, 0);
    for i in 0..NUM_CLOSURES {
        let cid = first_child_id + i as u16;
        outer.emit_u8_u16_u8(Opcode::NewClosure, 2, cid, NUV);
        for uv in 0..NUV {
            outer.emit_u8_u8_u8(Opcode::SetClosureUpval, 2, uv, 1);
        }
    }
    outer.emit_u8(Opcode::Ret, 2);
    let outer_id = u32::from(b.add_function(fn_build(outer_name, 3, 0, outer.finish())));

    let mut child_code = Emitter::new();
    child_code.emit_u8_u8(Opcode::GetUpval, 0, 0);
    child_code.emit_u8_u8(Opcode::LoadCell, 1, 0);
    child_code.emit_u8_u8(Opcode::GetUpval, 0, NUV - 1);
    child_code.emit_u8_u8(Opcode::LoadCell, 2, 0);
    child_code.emit_u8_u8_u8(Opcode::Add, 1, 1, 2);
    child_code.emit_u8(Opcode::Ret, 1);
    let child_bytes = child_code.finish();
    for _ in 0..NUM_CLOSURES {
        b.add_function(fn_build(child_name, 3, u16::from(NUV), child_bytes.clone()));
    }

    b.set_entry(outer_id);
    let bytes = b.finish();
    let view = verify_module_header(&bytes).unwrap();
    assert_eq!(
        super::super::verify_module::verify_module_all_reverse(&view),
        super::super::verify_module::ReverseOutcome::Verified
    );
    verify_module_all(&view).unwrap();
}

#[test]
fn wide_type_pool_stays_bounded_under_rotating_loop_reanalysis() {
    use super::super::verify_types::state::{AnalyzeScratch, WideTypePool};

    // Hostile rotating-capture loop: `ROTATE_REGS` upvalues rotate across the loop header so
    // the worklist re-analyzes the loop body `ROTATE_REGS` times, each pass rebuilding
    // `CLOSURES_PER_PASS` closures with `NUV` (> 32) cell captures. Without thresholded hash
    // indexing, `wide_types` grows as `ROTATE_REGS * CLOSURES_PER_PASS * (NUV + 1)`
    // (164,000+ entries below), whereas hybrid indexing bounds it by
    // `INDEX_THRESHOLD + distinct_types` (at most `NUV + 1` closure types plus
    // `ROTATE_REGS * ROTATE_REGS` distinct rotated `MaybeUpvals` masks).
    #[cfg(miri)]
    const ROTATE_REGS: u8 = 8;
    #[cfg(not(miri))]
    const ROTATE_REGS: u8 = 40;
    #[cfg(miri)]
    const CLOSURES_PER_PASS: usize = 8;
    #[cfg(not(miri))]
    const CLOSURES_PER_PASS: usize = 100;
    const NUV: u8 = 40;

    let mut b = ModuleBuilder::new();
    let name = b.intern_string("f");

    let mut child = Emitter::new();
    child.emit_u8_u8(Opcode::GetUpval, 0, 0);
    child.emit_u8_u8(Opcode::LoadCell, 1, 0);
    child.emit_u8(Opcode::Ret, 1);
    let child_id = u32::from(b.add_function(fn_build(name, 3, u16::from(NUV), child.finish())));

    let mut outer = Emitter::new();
    for i in 0..ROTATE_REGS {
        outer.emit_u8_u8(Opcode::GetUpval, 5 + i, i);
    }
    let loop_top = outer.pos();
    outer.emit_u8(Opcode::LoadZero, 0);
    outer.emit_u8_u8(Opcode::NewCell, 1, 0);
    for _ in 0..CLOSURES_PER_PASS {
        outer.emit_u8_u16_u8(Opcode::NewClosure, 2, child_id as u16, NUV);
        for uv in 0..NUV {
            outer.emit_u8_u8_u8(Opcode::SetClosureUpval, 2, uv, 1);
        }
    }
    outer.emit_u8_u8(Opcode::Mov, 3, 5);
    for i in 0..(ROTATE_REGS - 1) {
        outer.emit_u8_u8(Opcode::Mov, 5 + i, 6 + i);
    }
    outer.emit_u8_u8(Opcode::Mov, 5 + (ROTATE_REGS - 1), 3);
    outer.emit_u8(Opcode::LoadZero, 0);
    let (slot, pos) = outer.emit_jcond1(Opcode::JTrue, 0);
    outer.patch_i16(slot, pos, loop_top);
    outer.emit_u8(Opcode::Ret, 0);
    let outer_id = u32::from(b.add_function(fn_build(
        name,
        5 + u16::from(ROTATE_REGS),
        u16::from(ROTATE_REGS),
        outer.finish(),
    )));

    let mut main_e = Emitter::new();
    main_e.emit_u8(Opcode::LoadZero, 0);
    main_e.emit_u8_u16_u8(Opcode::NewClosure, 1, outer_id as u16, ROTATE_REGS);
    for uv in 0..ROTATE_REGS {
        main_e.emit_u8_u8_u8(Opcode::SetClosureUpval, 1, uv, 0);
    }
    main_e.emit_u8(Opcode::Ret, 1);
    let main_id = u32::from(b.add_function(fn_build(name, 3, 0, main_e.finish())));
    b.set_entry(main_id);

    let bytes = b.finish();
    let view = verify_module_header(&bytes).unwrap();
    verify_module_all(&view).unwrap();

    // Verify the exact pool bound deterministically via caller-owned `AnalyzeScratch`.
    let mut cache = VerifyCache::new_dense(3);
    verify_function_cached(&view, child_id, &mut cache).unwrap();
    let mut struct_scratch = super::super::StructScratch::default();
    let meta = super::super::verify_function_structure_into_scratch(
        &view,
        outer_id,
        &mut struct_scratch,
    )
    .unwrap();
    let decoded = struct_scratch.as_view(meta, &view);
    let mut analyze_scratch = AnalyzeScratch::default();
    super::super::verify_types::analyze_single_borrowed_with_scratch(
        &view,
        outer_id,
        &decoded,
        Some(&cache),
        &mut analyze_scratch,
    )
    .unwrap();

    // Only `NUV + 1` distinct wide closure types plus at most `ROTATE_REGS * ROTATE_REGS`
    // distinct rotated `MaybeUpvals` masks exist across all passes; total entries must stay
    // bounded by `INDEX_THRESHOLD + distinct_types` (far below unindexed
    // `ROTATE_REGS * CLOSURES_PER_PASS * (NUV + 1)`).
    let distinct_upper =
        usize::from(NUV) + 1 + usize::from(ROTATE_REGS) * usize::from(ROTATE_REGS);
    let unindexed_writes =
        usize::from(ROTATE_REGS) * CLOSURES_PER_PASS * (usize::from(NUV) + 1);
    assert!(
        analyze_scratch.wide_types_len() <= WideTypePool::INDEX_THRESHOLD + distinct_upper,
        "wide_types grew unboundedly: len={}",
        analyze_scratch.wide_types_len()
    );
    assert!(
        analyze_scratch.wide_types_len() < unindexed_writes / 2,
        "expected deduplication well below unindexed writes ({unindexed_writes}), got {}",
        analyze_scratch.wide_types_len()
    );
    assert!(analyze_scratch.wide_types_indexed());
}
