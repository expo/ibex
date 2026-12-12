#![cfg(all(feature = "laser-bc-verify", not(miri)))]
//! Phase 11 Step 11.1 (`LLP 0026.000`): Adversarial `9.2b` `UpvalDemands` SCC fixpoint,
//! `inst.closure_uninit`, `Mov` aliasing/value semantics, `a == b` uninit-closure join shortcut,
//! pre-write `try`/`catch` uninit-closure edges, rotating cyclic capture remapping, and
//! 10,000-case **structure-aware** multi-function closure-graph differential fuzzing!

use ibex_bc::format::{Emitter, ExceptionHandler, FuncBuild, ModuleBuilder};
use ibex_bc::laser_verify;
use ibex_bc::opcode::Opcode;
use ibex_bc::verify::{VerifyCache, verify_function, verify_function_cached, verify_module_header};

fn assert_fn_parity_exact_kind(bytes: &[u8], func_id: u32, ctx: &str) {
    let view = verify_module_header(bytes)
        .unwrap_or_else(|e| panic!("{ctx}: Stage 1 unexpectedly rejected: {e}"));
    let r = verify_function(&view, func_id);
    let l = laser_verify::verify_function_full(bytes, func_id);
    match (&r, &l) {
        (Ok(()), Ok(_)) => {}
        (Err(re), Err(laser_verify::ibc_cfg::LaserError::Fail(code))) => {
            assert!(
                *code != laser_verify::IBC_ERR_ARENA_OOM
                    && *code != laser_verify::IBC_ERR_FUNC_TOO_LARGE
                    && *code != laser_verify::IBC_ERR_CFG_FUEL_EXHAUSTED,
                "{ctx}: unexpected resource error Fail({code})"
            );
            let lkind = laser_verify::stage2_err_kind(*code);
            assert_eq!(
                lkind, re.kind,
                "{ctx}: exact Stage 2 error-kind mismatch (rust={}, laser={} code={code})",
                re.kind, lkind
            );
        }
        (Ok(()), Err(le)) => panic!("{ctx}: LaserConservativeReject: Rust Ok, Laser {le:?}"),
        (Err(re), Ok(_)) => panic!("{ctx}: LaserUncheckedAccept: Rust Err({re}), Laser Ok"),
        (_, Err(trap)) => panic!("{ctx}: Laser TRAP: {trap:?}"),
    }
}

fn assert_module_parity_accept_reject(bytes: &[u8], ctx: &str) {
    let view = verify_module_header(bytes)
        .unwrap_or_else(|e| panic!("{ctx}: Stage 1 unexpectedly rejected: {e}"));
    let mut vc = VerifyCache::new(view.header.num_functions as usize);
    let mut rust_ok = true;
    for fid in 0..view.header.num_functions {
        if verify_function_cached(&view, fid, &mut vc).is_err() {
            rust_ok = false;
            break;
        }
    }
    let laser_res = laser_verify::verify_module_full(bytes);
    if let Err(laser_verify::ibc_cfg::LaserError::Fail(code)) = laser_res {
        assert!(
            code != laser_verify::IBC_ERR_ARENA_OOM
                && code != laser_verify::IBC_ERR_FUNC_TOO_LARGE
                && code != laser_verify::IBC_ERR_CFG_FUEL_EXHAUSTED,
            "{ctx}: unexpected module resource error Fail({code})"
        );
    } else if let Err(trap) = laser_res {
        panic!("{ctx}: Laser module TRAP: {trap:?}");
    }
    assert_eq!(
        laser_res.is_ok(),
        rust_ok,
        "{ctx}: full-module accept/reject mismatch: rust_ok={rust_ok}, laser={laser_res:?}"
    );
}

fn make_cell_inner_fn() -> Vec<u8> {
    let mut e = Emitter::new();
    e.emit_u8_u8(Opcode::GetUpval, 0, 0);
    e.emit_u8_u8(Opcode::LoadCell, 1, 0);
    e.emit_u8(Opcode::Ret, 1);
    e.finish()
}

fn make_2cell_inner_fn() -> Vec<u8> {
    let mut e = Emitter::new();
    e.emit_u8_u8_u8(Opcode::GetUpvals, 0, 0, 2);
    e.emit_u8_u8(Opcode::LoadCell, 2, 0);
    e.emit_u8_u8(Opcode::LoadCell, 3, 1);
    e.emit_u8_u8_u8(Opcode::Add, 2, 2, 3);
    e.emit_u8(Opcode::Ret, 2);
    e.finish()
}

fn build_with_inner(inner_upvals: u16, inner_code: Vec<u8>, outer_regs: u16, build_outer: impl FnOnce(&mut Emitter, u16), outer_handlers: Vec<ExceptionHandler>) -> Vec<u8> {
    let mut mb = ModuleBuilder::new();
    let si = mb.intern_string("inner");
    let so = mb.intern_string("outer");
    let inner = mb.add_function(FuncBuild {
        name_str: si,
        num_regs: 4.max(inner_upvals + 2),
        num_params: 0,
        num_ics: 0,
        num_upvalues: inner_upvals,
        flags: 0,
        code: inner_code,
        handlers: vec![],
    });
    let mut eo = Emitter::new();
    build_outer(&mut eo, inner);
    let outer = mb.add_function(FuncBuild {
        name_str: so,
        num_regs: outer_regs,
        num_params: 0,
        num_ics: 0,
        num_upvalues: 0,
        flags: 0,
        code: eo.finish(),
        handlers: outer_handlers,
    });
    mb.set_entry(outer as u32);
    mb.finish()
}

#[test]
fn step_111_adversarial_mov_joins_try_catch_and_recursive_scc_parity() {
    // 1. Mov-then-init: `Mov r2, r1; SetClosureUpval r2, 0, cell; Ret r1` -> r1 stays uninit (`inst.closure_uninit`)!
    //    `Ret r2` -> initialized (`Ok`)!
    let b_mov_then_init_ret_r1 = build_with_inner(
        1,
        make_cell_inner_fn(),
        4,
        |e, inner| {
            e.emit_u8_i8(Opcode::LoadI8, 0, 1);
            e.emit_u8_u8(Opcode::NewCell, 3, 0);
            e.emit_u8_u16_u8(Opcode::NewClosure, 1, inner, 1);
            e.emit_u8_u8(Opcode::Mov, 2, 1);
            e.emit_u8_u8_u8(Opcode::SetClosureUpval, 2, 0, 3);
            e.emit_u8(Opcode::Ret, 1);
        },
        vec![],
    );
    assert_fn_parity_exact_kind(&b_mov_then_init_ret_r1, 1, "mov_then_init_ret_r1_uninit");

    let b_mov_then_init_ret_r2 = build_with_inner(
        1,
        make_cell_inner_fn(),
        4,
        |e, inner| {
            e.emit_u8_i8(Opcode::LoadI8, 0, 1);
            e.emit_u8_u8(Opcode::NewCell, 3, 0);
            e.emit_u8_u16_u8(Opcode::NewClosure, 1, inner, 1);
            e.emit_u8_u8(Opcode::Mov, 2, 1);
            e.emit_u8_u8_u8(Opcode::SetClosureUpval, 2, 0, 3);
            e.emit_u8(Opcode::Ret, 2);
        },
        vec![],
    );
    assert_fn_parity_exact_kind(&b_mov_then_init_ret_r2, 1, "mov_then_init_ret_r2_ok");

    // 2. Init-then-Mov into Call window -> Ok! Uninit Mov into Call window -> inst.closure_uninit!
    let b_init_then_mov_call = build_with_inner(
        1,
        make_cell_inner_fn(),
        6,
        |e, inner| {
            e.emit_u8_i8(Opcode::LoadI8, 0, 1);
            e.emit_u8_u8(Opcode::NewCell, 1, 0);
            e.emit_u8_u16_u8(Opcode::NewClosure, 2, inner, 1);
            e.emit_u8_u8_u8(Opcode::SetClosureUpval, 2, 0, 1);
            e.emit_u8_u8(Opcode::Mov, 3, 2);
            e.emit_u8_u8_u8(Opcode::Call, 5, 3, 0);
            e.emit_u8(Opcode::Ret, 5);
        },
        vec![],
    );
    assert_fn_parity_exact_kind(&b_init_then_mov_call, 1, "init_then_mov_call_ok");

    let b_uninit_mov_call = build_with_inner(
        1,
        make_cell_inner_fn(),
        6,
        |e, inner| {
            e.emit_u8_u16_u8(Opcode::NewClosure, 2, inner, 1);
            e.emit_u8_u8(Opcode::Mov, 3, 2);
            e.emit_u8_u8_u8(Opcode::Call, 5, 3, 0);
            e.emit_u8(Opcode::Ret, 5);
        },
        vec![],
    );
    assert_fn_parity_exact_kind(&b_uninit_mov_call, 1, "uninit_mov_call_reject");

    // 3. `a == b` join shortcut: two identical incompletely-initialized closures join before final SetClosureUpval -> MUST ACCEPT!
    let b_eq_join_uninit = build_with_inner(
        2,
        make_2cell_inner_fn(),
        5,
        |e, inner| {
            e.emit_u8_i8(Opcode::LoadI8, 0, 1);
            e.emit_u8_u8(Opcode::NewCell, 1, 0);
            e.emit_u8_u16_u8(Opcode::NewClosure, 2, inner, 2);
            e.emit_u8_u8_u8(Opcode::SetClosureUpval, 2, 0, 1); // only slot 0 init!
            let (j1, p1) = e.emit_jcond1(Opcode::JTrue, 0);
            e.emit_u8_i8(Opcode::LoadI8, 3, 2); // branch A leaves r2 identically half-init
            let (j2, p2) = e.emit_jmp(Opcode::Jmp);
            let lbl_b = e.pos();
            e.emit_u8_i8(Opcode::LoadI8, 3, 3); // branch B leaves r2 identically half-init
            let lbl_join = e.pos();
            e.patch_i16(j1, p1, lbl_b);
            e.patch_i16(j2, p2, lbl_join);
            // After join, r2 MUST still be Closure(inner, nuv=2, cell_init={0}), NOT UninitClosure!
            e.emit_u8_u8_u8(Opcode::SetClosureUpval, 2, 1, 1);
            e.emit_u8(Opcode::Ret, 2);
        },
        vec![],
    );
    assert_fn_parity_exact_kind(&b_eq_join_uninit, 1, "eq_join_uninit_shortcut_accept");

    // 4. Divergent join: branch A holds uninit closure in r2, branch B holds int in r2 -> joins to UninitClosure -> Ret r2 rejects!
    let b_div_join_uninit = build_with_inner(
        1,
        make_cell_inner_fn(),
        4,
        |e, inner| {
            e.emit_u8_i8(Opcode::LoadI8, 0, 1);
            let (j1, p1) = e.emit_jcond1(Opcode::JTrue, 0);
            e.emit_u8_u16_u8(Opcode::NewClosure, 2, inner, 1);
            let (j2, p2) = e.emit_jmp(Opcode::Jmp);
            let lbl_b = e.pos();
            e.emit_u8_i8(Opcode::LoadI8, 2, 7);
            let lbl_join = e.pos();
            e.patch_i16(j1, p1, lbl_b);
            e.patch_i16(j2, p2, lbl_join);
            e.emit_u8(Opcode::Ret, 2);
        },
        vec![],
    );
    assert_fn_parity_exact_kind(&b_div_join_uninit, 1, "divergent_join_uninit_closure_reject");

    // 5. Partial cell_init intersection across branches: branch A sets slot 0, branch B sets slot 1 -> join has {} -> missing cells!
    let b_intersect_missing = build_with_inner(
        2,
        make_2cell_inner_fn(),
        4,
        |e, inner| {
            e.emit_u8_i8(Opcode::LoadI8, 0, 1);
            e.emit_u8_u8(Opcode::NewCell, 1, 0);
            e.emit_u8_u16_u8(Opcode::NewClosure, 2, inner, 2);
            let (j1, p1) = e.emit_jcond1(Opcode::JTrue, 0);
            e.emit_u8_u8_u8(Opcode::SetClosureUpval, 2, 0, 1);
            let (j2, p2) = e.emit_jmp(Opcode::Jmp);
            let lbl_b = e.pos();
            e.emit_u8_u8_u8(Opcode::SetClosureUpval, 2, 1, 1);
            let lbl_join = e.pos();
            e.patch_i16(j1, p1, lbl_b);
            e.patch_i16(j2, p2, lbl_join);
            e.emit_u8(Opcode::Ret, 2);
        },
        vec![],
    );
    assert_fn_parity_exact_kind(&b_intersect_missing, 1, "cell_init_intersection_missing_reject");

    // 6. Pre-write try/catch uninit closure escape: throwable op inside try leaks uninit r2 to catch handler!
    let b_try_uninit_leak = {
        let mut mb = ModuleBuilder::new();
        let si = mb.intern_string("inner");
        let so = mb.intern_string("outer");
        let inner = mb.add_function(FuncBuild {
            name_str: si,
            num_regs: 3,
            num_params: 0,
            num_ics: 0,
            num_upvalues: 1,
            flags: 0,
            code: make_cell_inner_fn(),
            handlers: vec![],
        });
        let mut e = Emitter::new();
        e.emit_u8_i8(Opcode::LoadI8, 0, 1);
        e.emit_u8_u8(Opcode::NewCell, 1, 0);
        let try_start = e.pos() as u32;
        e.emit_u8_u16_u8(Opcode::NewClosure, 2, inner, 1);
        e.emit_u8_u8_u8(Opcode::Add, 0, 0, 0); // catchable throw BEFORE SetClosureUpval!
        e.emit_u8_u8_u8(Opcode::SetClosureUpval, 2, 0, 1);
        e.emit_u8(Opcode::Ret, 2);
        let try_end = e.pos() as u32;
        let handler_pc = e.pos() as u32;
        e.emit_u8(Opcode::Ret, 2); // leaks uninit r2!
        let outer = mb.add_function(FuncBuild {
            name_str: so,
            num_regs: 4,
            num_params: 0,
            num_ics: 0,
            num_upvalues: 0,
            flags: 0,
            code: e.finish(),
            handlers: vec![ExceptionHandler {
                try_start,
                try_end,
                handler_pc,
                exc_reg: 3,
                pad: 0,
            }],
        });
        mb.set_entry(outer as u32);
        mb.finish()
    };
    assert_fn_parity_exact_kind(&b_try_uninit_leak, 1, "try_catch_uninit_closure_leak_reject");

    // 7. Mutually recursive SCC with rotating capture indices (A(u0,u1,u2) -> B(u1,u2,u0) -> A(...))
    //    where B demands u2 as cell => propagates around cycle to demand ALL 3 slots as cells on both A and B!
    {
        let mut mb = ModuleBuilder::new();
        let sa = mb.intern_string("A");
        let sb = mb.intern_string("B");
        let sm = mb.intern_string("main");
        // fn 0 (A, 3 upvals): captures B with rotated (u1, u2, u0)
        let mut ea = Emitter::new();
        ea.emit_u8_u8_u8(Opcode::GetUpvals, 0, 0, 3);
        ea.emit_u8_u16_u8(Opcode::NewClosure, 3, 1, 3);
        ea.emit_u8_u8_u8(Opcode::SetClosureUpval, 3, 0, 1);
        ea.emit_u8_u8_u8(Opcode::SetClosureUpval, 3, 1, 2);
        ea.emit_u8_u8_u8(Opcode::SetClosureUpval, 3, 2, 0);
        ea.emit_u8(Opcode::Ret, 3);
        // fn 1 (B, 3 upvals): LoadCell on u2, captures A with (u0, u1, u2)
        let mut eb = Emitter::new();
        eb.emit_u8_u8_u8(Opcode::GetUpvals, 0, 0, 3);
        eb.emit_u8_u8(Opcode::LoadCell, 4, 2);
        eb.emit_u8_u16_u8(Opcode::NewClosure, 3, 0, 3);
        eb.emit_u8_u8_u8(Opcode::SetClosureUpval, 3, 0, 0);
        eb.emit_u8_u8_u8(Opcode::SetClosureUpval, 3, 1, 1);
        eb.emit_u8_u8_u8(Opcode::SetClosureUpval, 3, 2, 2);
        eb.emit_u8(Opcode::Ret, 3);
        // fn 2 (main): passes 3 cells -> Ok; vs passes int in slot 0 -> inst.cell_type!
        let make_mod = |pass_all_cells: bool| {
            let mut m = ModuleBuilder::new();
            let s0 = m.intern_string("A");
            let s1 = m.intern_string("B");
            let s2 = m.intern_string("main");
            m.add_function(FuncBuild {
                name_str: s0,
                num_regs: 5,
                num_params: 0,
                num_ics: 0,
                num_upvalues: 3,
                flags: 0,
                code: ea.finish(),
                handlers: vec![],
            });
            m.add_function(FuncBuild {
                name_str: s1,
                num_regs: 5,
                num_params: 0,
                num_ics: 0,
                num_upvalues: 3,
                flags: 0,
                code: eb.finish(),
                handlers: vec![],
            });
            let mut em = Emitter::new();
            em.emit_u8_i8(Opcode::LoadI8, 0, 5);
            em.emit_u8_u8(Opcode::NewCell, 1, 0);
            em.emit_u8_u16_u8(Opcode::NewClosure, 2, 0, 3);
            em.emit_u8_u8_u8(Opcode::SetClosureUpval, 2, 0, if pass_all_cells { 1 } else { 0 });
            em.emit_u8_u8_u8(Opcode::SetClosureUpval, 2, 1, 1);
            em.emit_u8_u8_u8(Opcode::SetClosureUpval, 2, 2, 1);
            em.emit_u8(Opcode::Ret, 2);
            m.add_function(FuncBuild {
                name_str: s2,
                num_regs: 4,
                num_params: 0,
                num_ics: 0,
                num_upvalues: 0,
                flags: 0,
                code: em.finish(),
                handlers: vec![],
            });
            m.set_entry(2);
            m.finish()
        };
        let _ = (sa, sb, sm, mb);
        let ok_rot = make_mod(true);
        for fid in 0..3 {
            assert_fn_parity_exact_kind(&ok_rot, fid, "rotating_scc_ok");
        }
        assert_module_parity_accept_reject(&ok_rot, "rotating_scc_ok_mod");
    }
    // Re-build bad rotating SCC cleanly
    {
        let mut ea = Emitter::new();
        ea.emit_u8_u8_u8(Opcode::GetUpvals, 0, 0, 3);
        ea.emit_u8_u16_u8(Opcode::NewClosure, 3, 1, 3);
        ea.emit_u8_u8_u8(Opcode::SetClosureUpval, 3, 0, 1);
        ea.emit_u8_u8_u8(Opcode::SetClosureUpval, 3, 1, 2);
        ea.emit_u8_u8_u8(Opcode::SetClosureUpval, 3, 2, 0);
        ea.emit_u8(Opcode::Ret, 3);
        let mut eb = Emitter::new();
        eb.emit_u8_u8_u8(Opcode::GetUpvals, 0, 0, 3);
        eb.emit_u8_u8(Opcode::LoadCell, 4, 2);
        eb.emit_u8_u16_u8(Opcode::NewClosure, 3, 0, 3);
        eb.emit_u8_u8_u8(Opcode::SetClosureUpval, 3, 0, 0);
        eb.emit_u8_u8_u8(Opcode::SetClosureUpval, 3, 1, 1);
        eb.emit_u8_u8_u8(Opcode::SetClosureUpval, 3, 2, 2);
        eb.emit_u8(Opcode::Ret, 3);
        let mut em = Emitter::new();
        em.emit_u8_i8(Opcode::LoadI8, 0, 5);
        em.emit_u8_u8(Opcode::NewCell, 1, 0);
        em.emit_u8_u16_u8(Opcode::NewClosure, 2, 0, 3);
        em.emit_u8_u8_u8(Opcode::SetClosureUpval, 2, 0, 0); // non-cell into rotated cell slot!
        em.emit_u8_u8_u8(Opcode::SetClosureUpval, 2, 1, 1);
        em.emit_u8_u8_u8(Opcode::SetClosureUpval, 2, 2, 1);
        em.emit_u8(Opcode::Ret, 2);
        let mut m = ModuleBuilder::new();
        let s0 = m.intern_string("A");
        let s1 = m.intern_string("B");
        let s2 = m.intern_string("main");
        m.add_function(FuncBuild { name_str: s0, num_regs: 5, num_params: 0, num_ics: 0, num_upvalues: 3, flags: 0, code: ea.finish(), handlers: vec![] });
        m.add_function(FuncBuild { name_str: s1, num_regs: 5, num_params: 0, num_ics: 0, num_upvalues: 3, flags: 0, code: eb.finish(), handlers: vec![] });
        m.add_function(FuncBuild { name_str: s2, num_regs: 4, num_params: 0, num_ics: 0, num_upvalues: 0, flags: 0, code: em.finish(), handlers: vec![] });
        m.set_entry(2);
        let bad_rot = m.finish();
        assert_fn_parity_exact_kind(&bad_rot, 2, "rotating_scc_bad_cell_type");
        assert_module_parity_accept_reject(&bad_rot, "rotating_scc_bad_mod");
    }

    // 8. `verify_tests.rs` test #5 asymmetry: A <-> B where B leaks uninit closure of A!
    //    `verify_function(A)` MUST ACCEPT (enforce_complete=false on B during SCC);
    //    `verify_function(B)` MUST REJECT with `inst.closure_uninit`!
    {
        let mut m = ModuleBuilder::new();
        let sa = m.intern_string("A");
        let sb = m.intern_string("B");
        // A (fn 0, 1 upval): LoadCell u0; create B (1 upval) passing u0; Ret B
        let mut ea = Emitter::new();
        ea.emit_u8_u8(Opcode::GetUpval, 0, 0);
        ea.emit_u8_u8(Opcode::LoadCell, 1, 0);
        ea.emit_u8_u16_u8(Opcode::NewClosure, 2, 1, 1);
        ea.emit_u8_u8_u8(Opcode::SetClosureUpval, 2, 0, 0);
        ea.emit_u8(Opcode::Ret, 2);
        // B (fn 1, 1 upval): LoadCell u0; create A (1 upval) WITHOUT SetClosureUpval; Ret A (uninit leak!)
        let mut eb = Emitter::new();
        eb.emit_u8_u8(Opcode::GetUpval, 0, 0);
        eb.emit_u8_u8(Opcode::LoadCell, 1, 0);
        eb.emit_u8_u16_u8(Opcode::NewClosure, 2, 0, 1);
        eb.emit_u8(Opcode::Ret, 2);
        m.add_function(FuncBuild { name_str: sa, num_regs: 3, num_params: 0, num_ics: 0, num_upvalues: 1, flags: 0, code: ea.finish(), handlers: vec![] });
        m.add_function(FuncBuild { name_str: sb, num_regs: 3, num_params: 0, num_ics: 0, num_upvalues: 1, flags: 0, code: eb.finish(), handlers: vec![] });
        let bytes = m.finish();
        assert_fn_parity_exact_kind(&bytes, 0, "scc_asymmetry_fnA_accepts");
        assert_fn_parity_exact_kind(&bytes, 1, "scc_asymmetry_fnB_rejects_uninit");
    }

    // 9. MaybeUpvals conflict: diamond merges Upval(0) and Upval(1) into r2, then r2 used as JS value,
    //    then LoadCell on Upval(1) -> `inst.upval_type`!
    {
        let mut m = ModuleBuilder::new();
        let sf = m.intern_string("f");
        let mut e = Emitter::new();
        e.emit_u8_i8(Opcode::LoadI8, 0, 1);
        let (j1, p1) = e.emit_jcond1(Opcode::JTrue, 0);
        e.emit_u8_u8(Opcode::GetUpval, 2, 0);
        let (j2, p2) = e.emit_jmp(Opcode::Jmp);
        let lb = e.pos();
        e.emit_u8_u8(Opcode::GetUpval, 2, 1);
        let lj = e.pos();
        e.patch_i16(j1, p1, lb);
        e.patch_i16(j2, p2, lj);
        // Use merged MaybeUpvals({0,1}) as JS val -> demands value={0,1}
        e.emit_u8_u8_u8(Opcode::Add, 3, 2, 0);
        // Now use Upval(1) as Cell -> conflict (`inst.upval_type`)!
        e.emit_u8_u8(Opcode::GetUpval, 4, 1);
        e.emit_u8_u8(Opcode::LoadCell, 3, 4);
        e.emit_u8(Opcode::Ret, 3);
        m.add_function(FuncBuild { name_str: sf, num_regs: 5, num_params: 0, num_ics: 0, num_upvalues: 2, flags: 0, code: e.finish(), handlers: vec![] });
        let bytes = m.finish();
        assert_fn_parity_exact_kind(&bytes, 0, "maybe_upvals_conflict_inst_upval_type");
    }

    // 10. Positive-upvalue root requeued by growing child (`Astra Pass 1 #3`):
    //     root (fn 0, 1 upval) captures child (fn 1, 1 upval) passing u0; child does NOT capture root
    //     (`reaches_root == false`), child demands u0 as Cell -> root must propagate cell demand on u0
    //     and conflict if root also uses u0 as JS value!
    {
        let mut m = ModuleBuilder::new();
        let s0 = m.intern_string("root");
        let s1 = m.intern_string("child");
        let mut er = Emitter::new();
        er.emit_u8_u8(Opcode::GetUpval, 0, 0);
        er.emit_u8_u8_u8(Opcode::Add, 1, 0, 0); // uses u0 as JS value!
        er.emit_u8_u16_u8(Opcode::NewClosure1, 2, 1, 0); // passes u0 to child which needs Cell!
        er.emit_u8(Opcode::Ret, 2);
        let mut ec = Emitter::new();
        ec.emit_u8_u8(Opcode::GetUpval, 0, 0);
        ec.emit_u8_u8(Opcode::LoadCell, 1, 0);
        ec.emit_u8(Opcode::Ret, 1);
        m.add_function(FuncBuild { name_str: s0, num_regs: 3, num_params: 0, num_ics: 0, num_upvalues: 1, flags: 0, code: er.finish(), handlers: vec![] });
        m.add_function(FuncBuild { name_str: s1, num_regs: 2, num_params: 0, num_ics: 0, num_upvalues: 1, flags: 0, code: ec.finish(), handlers: vec![] });
        let bytes = m.finish();
        assert_fn_parity_exact_kind(&bytes, 0, "root_upval_conflict_via_child_newclosure1");
    }
}

#[test]
fn step_111_structure_aware_10000_closure_graph_differential_fuzz() {
    let mut seed: u64 = 0x1119_2B5E_ED42_9001u64;
    let mut next = || -> u64 {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed
    };

    let mut both_accept = 0usize;
    let mut both_reject = 0usize;
    let mut kind_checked = 0usize;

    for case in 0..10_000usize {
        let n_fns = 2 + ((next() as usize) % 4); // 2..=5 functions in a multi-function closure graph
        let mut mb = ModuleBuilder::new();
        let mut names = Vec::with_capacity(n_fns);
        for i in 0..n_fns {
            names.push(mb.intern_string(&format!("f{i}")));
        }
        let upvals: Vec<u16> = (0..n_fns)
            .map(|i| if i == 0 { (next() % 3) as u16 } else { (1 + (next() % 4)) as u16 })
            .collect();

        for fid in 0..n_fns {
            let nuv = upvals[fid];
            let nregs: u16 = 6;
            let mut e = Emitter::new();
            // Seed a plain value in r0 and optionally a cell in r1
            e.emit_u8_i8(Opcode::LoadI8, 0, 1);
            if (next() & 1) == 0 {
                e.emit_u8_u8(Opcode::NewCell, 1, 0);
            } else {
                e.emit_u8_i8(Opcode::LoadI8, 1, 2);
            }
            // Optionally load upvalues into r2/r3
            if nuv > 0 && (next() % 3) != 0 {
                let u = (next() % (nuv as u64)) as u8;
                e.emit_u8_u8(Opcode::GetUpval, 2, u);
                if nuv >= 2 && (next() & 1) == 0 {
                    e.emit_u8_u8_u8(Opcode::GetUpvals, 2, 0, 2);
                }
            }
            // Optionally emit a diamond CFG join over r2 or r4
            let has_diamond = (next() % 3) == 0;
            let mut j1 = (0, 0);
            if has_diamond {
                j1 = e.emit_jcond1(Opcode::JTrue, 0);
            }
            // Emit 1..=3 closure / cell / mov / arithmetic ops
            let ops_a = 1 + ((next() as usize) % 3);
            for _ in 0..ops_a {
                match next() % 7 {
                    0 => {
                        let dst = (2 + (next() % 4)) as u8;
                        let tgt = (next() as usize) % n_fns;
                        let tgt_nuv = upvals[tgt] as u8;
                        if tgt_nuv == 1 && (next() & 1) == 0 {
                            let src = (next() % 6) as u8;
                            e.emit_u8_u16_u8(Opcode::NewClosure1, dst, tgt as u16, src);
                        } else {
                            e.emit_u8_u16_u8(Opcode::NewClosure, dst, tgt as u16, tgt_nuv);
                            // Initialize 0..=tgt_nuv slots
                            for slot in 0..tgt_nuv {
                                if (next() % 4) != 0 {
                                    let vreg = (next() % 4) as u8;
                                    e.emit_u8_u8_u8(Opcode::SetClosureUpval, dst, slot, vreg);
                                }
                            }
                        }
                    }
                    1 => {
                        let dst = (next() % 6) as u8;
                        let src = (next() % 6) as u8;
                        e.emit_u8_u8(Opcode::Mov, dst, src);
                    }
                    2 => {
                        let cell_r = (next() % 4) as u8;
                        e.emit_u8_u8(Opcode::LoadCell, 5, cell_r);
                    }
                    3 => {
                        let cell_r = (next() % 4) as u8;
                        let val_r = (next() % 5) as u8;
                        e.emit_u8_u8(Opcode::StoreCell, cell_r, val_r);
                    }
                    4 => {
                        let src = (next() % 5) as u8;
                        e.emit_u8_u8_u8(Opcode::Add, 5, src, 0);
                    }
                    5 => {
                        let cl_r = (2 + (next() % 3)) as u8;
                        let slot = (next() % 3) as u8;
                        let val_r = (next() % 4) as u8;
                        e.emit_u8_u8_u8(Opcode::SetClosureUpval, cl_r, slot, val_r);
                    }
                    _ => {
                        if nuv > 0 {
                            let dst = (2 + (next() % 3)) as u8;
                            let u = (next() % (nuv as u64)) as u8;
                            e.emit_u8_u8(Opcode::GetUpval, dst, u);
                        }
                    }
                }
            }
            if has_diamond {
                let j2 = e.emit_jmp(Opcode::Jmp);
                let lb = e.pos();
                e.patch_i16(j1.0, j1.1, lb);
                match next() % 3 {
                    0 => {
                        if nuv > 0 {
                            e.emit_u8_u8(Opcode::GetUpval, 2, (next() % (nuv as u64)) as u8);
                        } else {
                            e.emit_u8_i8(Opcode::LoadI8, 2, 9);
                        }
                    }
                    1 => {
                        let tgt = (next() as usize) % n_fns;
                        e.emit_u8_u16_u8(Opcode::NewClosure, 4, tgt as u16, upvals[tgt] as u8);
                    }
                    _ => {
                        e.emit_u8_i8(Opcode::LoadI8, 4, 7);
                    }
                }
                let lj = e.pos();
                e.patch_i16(j2.0, j2.1, lj);
            }
            let ret_r = (next() % 6) as u8;
            e.emit_u8(Opcode::Ret, ret_r);

            mb.add_function(FuncBuild {
                name_str: names[fid],
                num_regs: nregs,
                num_params: 0,
                num_ics: 0,
                num_upvalues: nuv,
                flags: 0,
                code: e.finish(),
                handlers: vec![],
            });
        }
        mb.set_entry(0);
        let bytes = mb.finish();

        let view = verify_module_header(&bytes).expect("generated graph must pass Stage 1");
        let target_fid = (case % n_fns) as u32;
        let rust_res = verify_function(&view, target_fid);
        let laser_res = laser_verify::verify_function_full(&bytes, target_fid);

        match (&rust_res, &laser_res) {
            (Ok(()), Ok(_)) => both_accept += 1,
            (Err(re), Err(laser_verify::ibc_cfg::LaserError::Fail(code))) => {
                assert!(
                    *code != laser_verify::IBC_ERR_ARENA_OOM
                        && *code != laser_verify::IBC_ERR_FUNC_TOO_LARGE
                        && *code != laser_verify::IBC_ERR_CFG_FUEL_EXHAUSTED,
                    "fuzz case {case} fn {target_fid}: unexpected resource limit Fail({code})"
                );
                let lkind = laser_verify::stage2_err_kind(*code);
                // Because Laser mirrors verify_types.rs discovery & worklist order, even error kind agrees!
                assert_eq!(
                    lkind, re.kind,
                    "fuzz case {case} fn {target_fid}: error kind mismatch rust={} laser={} (code={code})",
                    re.kind, lkind
                );
                both_reject += 1;
                kind_checked += 1;
            }
            (Ok(()), Err(le)) => panic!("fuzz case {case} fn {target_fid}: LaserConservativeReject: {le:?}"),
            (Err(re), Ok(_)) => panic!("fuzz case {case} fn {target_fid}: LaserUncheckedAccept: rust={re:?}"),
            (_, Err(trap)) => panic!("fuzz case {case} fn {target_fid}: Laser TRAP: {trap:?}"),
        }

        // Also check full-module cached parity every 10th case!
        if case % 10 == 0 {
            assert_module_parity_accept_reject(&bytes, &format!("fuzz_mod_{case}"));
        }
    }

    assert!(both_accept > 200, "non-vacuous fuzz check: expected >200 BothAccept, got {both_accept}");
    assert!(both_reject > 2000, "non-vacuous fuzz check: expected >2000 BothReject, got {both_reject}");
    eprintln!(
        "[Step 11.1 10,000-case closure-graph fuzz] BothAccept={both_accept} | BothReject={both_reject} | ExactKindChecked={kind_checked} | Mismatches=0 | Traps=0"
    );
}

#[test]
fn step_120c_sparse_non_any_register_word_boundaries_63_64_127_128_191_192_255() {
    // Laser LLP 0027.000 Step 12.0c: sparse `Mask256` `non_any` bitset boundary parity
    // across all four 64-bit word transitions (`63/64`, `127/128`, `191/192`, `255`), exercising:
    //  - unvisited leader sparse copy (`sparse_copy_word_to_leader`),
    //  - visited leader union join (`dm | inc_word`, incl. Cell+Any -> Any clearing the bit, AND
    //    ConstStr(s0)+ConstStr(s1) -> Any clearing the bit, AND Closure(mask1)+Closure(mask2)
    //    keeping the bit set while changing the semantic slot!),
    //  - `load_leader_state` clearing stale bits in high words (`w1`, `w2`, `w3`)!
    let make_boundary_mod = |escape_high_reg: Option<u8>, clear_on_join: bool| {
        let mut mb = ModuleBuilder::new();
        let s_main = mb.intern_string("main");
        let s_a = mb.intern_string("a");
        let s_b = mb.intern_string("b");
        let mut e = Emitter::new();

        // Populate non-Any types (Cell, Object, ConstStr) straddling every 64-bit word boundary!
        e.emit_u8_i8(Opcode::LoadI8, 0, 1);
        for &r in &[63u8, 64, 127, 128, 191, 192, 255] {
            e.emit_u8_u8(Opcode::NewCell, r, 0);
        }
        e.emit_u8_u16(Opcode::LoadStr16, 62, s_a as u16);
        e.emit_u8_u16(Opcode::LoadStr16, 129, s_a as u16);
        e.emit_u8_u16(Opcode::LoadStr16, 190, s_a as u16);
        e.emit_u8_u16(Opcode::LoadStr16, 254, s_a as u16);

        let j_else = e.emit_jcond1(Opcode::JFalse, 0);
        // Then-branch: optionally clobber high-word boundary cells to Any (or different ConstStr)
        if clear_on_join {
            for &r in &[64u8, 128, 192, 255] {
                e.emit_u8_i8(Opcode::LoadI8, r, 2);
            }
            e.emit_u8_u16(Opcode::LoadStr16, 254, s_b as u16);
        }
        let j_join = e.emit_jmp(Opcode::Jmp);

        let l_else = e.pos();
        e.patch_i16(j_else.0, j_else.1, l_else);
        // Else-branch: set an extra high-word Cell at 253 that does NOT exist in then-branch
        e.emit_u8_u8(Opcode::NewCell, 253, 0);

        let l_join = e.pos();
        e.patch_i16(j_join.0, j_join.1, l_join);

        // Post-join: LoadCell on surviving cells (63, 127, 191) and optionally on joined/clobbered reg!
        e.emit_u8_u8(Opcode::LoadCell, 1, 63);
        e.emit_u8_u8(Opcode::LoadCell, 2, 127);
        e.emit_u8_u8(Opcode::LoadCell, 3, 191);
        if let Some(bad_r) = escape_high_reg {
            // Return a Cell (inst.cell_escape) OR LoadCell on a joined-to-Any reg (inst.cell_type)!
            if clear_on_join {
                e.emit_u8_u8(Opcode::LoadCell, 4, bad_r);
                e.emit_u8(Opcode::Ret, 4);
            } else {
                e.emit_u8(Opcode::Ret, bad_r);
            }
        } else {
            e.emit_u8(Opcode::Ret, 1);
        }

        mb.add_function(FuncBuild {
            name_str: s_main,
            num_regs: 256,
            num_params: 0,
            num_ics: 0,
            num_upvalues: 0,
            flags: 0,
            code: e.finish(),
            handlers: vec![],
        });
        mb.set_entry(0);
        mb.finish()
    };

    // Valid high-word joins (both keeping and clearing bits across w0..w3)
    assert_fn_parity_exact_kind(&make_boundary_mod(None, false), 0, "word_bounds_ok_keep");
    assert_fn_parity_exact_kind(&make_boundary_mod(None, true), 0, "word_bounds_ok_clear");

    // Cell escape at EVERY boundary register (63, 64, 127, 128, 191, 192, 255) -> inst.cell_escape!
    for &r in &[63u8, 64, 127, 128, 191, 192, 255] {
        assert_fn_parity_exact_kind(
            &make_boundary_mod(Some(r), false),
            0,
            &format!("word_bounds_escape_r{r}"),
        );
    }
    // LoadCell on registers joined Cell+Any -> Any across w1, w2, w3 (64, 128, 192, 255, 253) -> inst.cell_type!
    for &r in &[64u8, 128, 192, 253, 255] {
        assert_fn_parity_exact_kind(
            &make_boundary_mod(Some(r), true),
            0,
            &format!("word_bounds_cleared_cell_r{r}"),
        );
    }
}
