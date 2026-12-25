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
