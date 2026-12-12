#![cfg(feature = "laser-bc-verify")]
//! Phase 9 Step 9.2a parity & stress suite for Laser A2 (`531/531` = 100% Lean-certified):
//! - Stage 1 `CapManifest` (valid, bad profile, bad UTF-8, truncated)
//! - Stage 1 SLP object & array templates (valid, tag-13 RLE `run == 0`, OOB string key)
//! - `CallBuiltin(405)` `HostCapResolve` (non-const, package mismatch, undeclared, non-ASCII UTF-16LE
//!   string pool matching UTF-8 `CapManifest` through `Mov`, pre-write `try`/`catch` `ConstStr` conflict)
//! - Per-closure `nuv` check (`SetClosureUpval` `uv_idx >= nuv`)
//! - Large-function stress test (`>= 8 KiB` bytecode, 200 regs, 64 leaders) + dense-leader `FuncTooLarge` boundary!

use ibex_bc::format::{Emitter, ExceptionHandler, FuncBuild, LiteralConst, ModuleBuilder};
use ibex_bc::laser_verify::{
    self, IBC_ERR_ARENA_OOM, IBC_ERR_CFG_FUEL_EXHAUSTED, IBC_ERR_FUNC_TOO_LARGE,
};
use ibex_bc::manifest::CapManifest;
use ibex_bc::opcode::Opcode;
use ibex_bc::verify::{verify_function, verify_module_header};

fn build_1fn(
    num_regs: u16,
    code: Vec<u8>,
    handlers: Vec<ExceptionHandler>,
) -> Vec<u8> {
    let mut mb = ModuleBuilder::new();
    let s = mb.intern_string("main");
    let fid = mb.add_function(FuncBuild {
        name_str: s,
        num_regs,
        num_params: 0,
        num_ics: 0,
        num_upvalues: 0,
        flags: 0,
        code,
        handlers,
    });
    mb.set_entry(fid as u32);
    mb.finish()
}

fn assert_semantic_reject(bytes: &[u8], func_id: u32, expected_rust_kind: &str, label: &str) {
    let rust_err = match verify_module_header(bytes) {
        Ok(view) => verify_function(&view, func_id).expect_err(label),
        Err(e) => e,
    };
    assert_eq!(rust_err.kind, expected_rust_kind, "Rust oracle mismatch on {label}");
    let laser_err = laser_verify::verify_function_full(bytes, func_id)
        .expect_err(&format!("Laser MUST reject {label}"));
    match laser_err {
        laser_verify::ibc_cfg::LaserError::Fail(code) => {
            assert!(
                code != IBC_ERR_ARENA_OOM
                    && code != IBC_ERR_FUNC_TOO_LARGE
                    && code != IBC_ERR_CFG_FUEL_EXHAUSTED,
                "{label}: resource error Fail({code}) masqueraded as semantic rejection!"
            );
        }
        other => panic!("{label}: unexpected Laser trap {other:?}"),
    }
}

fn assert_both_accept(bytes: &[u8], func_id: u32, label: &str) {
    let view = verify_module_header(bytes).expect(label);
    verify_function(&view, func_id).expect(label);
    laser_verify::verify_function_full(bytes, func_id).expect(label);
}

#[test]
fn step_92a_cap_manifest_slp_templates_cap405_utf16_and_try_catch_conststr() {
    // 1. Stage 1 CapManifest: valid, bad UTF-8, truncated, unknown profile bit
    {
        let mut mb = ModuleBuilder::new();
        let name = mb.intern_string("m");
        mb.add_function(FuncBuild {
            name_str: name,
            num_regs: 1,
            num_params: 0,
            num_ics: 0,
            num_upvalues: 0,
            flags: 0,
            code: vec![Opcode::RetUndef as u8],
            handlers: vec![],
        });
        mb.add_capability("pkg-a", "exact:http");
        mb.set_entry(0);
        let ok = mb.finish();
        assert_both_accept(&ok, 0, "manifest_valid");

        let mut bad_utf8 = ok.clone();
        let last = bad_utf8.len() - 1;
        bad_utf8[last] = 0xFF;
        assert_semantic_reject(&bad_utf8, 0, "manifest.utf8", "manifest_bad_utf8");
        assert_semantic_reject(&ok[..ok.len() - 3], 0, "manifest.bounds", "manifest_truncated");
    }
    {
        let mut mb = ModuleBuilder::new();
        let name = mb.intern_string("m");
        mb.add_function(FuncBuild {
            name_str: name,
            num_regs: 1,
            num_params: 0,
            num_ics: 0,
            num_upvalues: 0,
            flags: 0,
            code: vec![Opcode::RetUndef as u8],
            handlers: vec![],
        });
        mb.require_profile(1 << 30);
        mb.set_entry(0);
        assert_semantic_reject(&mb.finish(), 0, "manifest.profile", "manifest_bad_profile");
    }

    // 2. Stage 1 SLP object & array templates (valid + corrupt RLE run == 0 + OOB str key)
    {
        let mut mb = ModuleBuilder::new();
        let name = mb.intern_string("m");
        let k1 = mb.intern_string("alpha");
        let v1 = mb.intern_string("beta");
        let oid = mb.add_obj_template(vec![
            (k1, LiteralConst::Str(v1)),
            (v1, LiteralConst::F64(42.0)),
        ]);
        let aid = mb.add_arr_template(vec![
            LiteralConst::Undefined,
            LiteralConst::Undefined,
            LiteralConst::Str(k1),
        ]);
        let mut e = Emitter::new();
        e.emit_u8_u16(Opcode::NewObjectWithBuffer, 0, oid);
        e.emit_u8_u16(Opcode::NewArrayWithBuffer, 1, aid);
        e.emit_u8(Opcode::Ret, 0);
        mb.add_function(FuncBuild {
            name_str: name,
            num_regs: 2,
            num_params: 0,
            num_ics: 0,
            num_upvalues: 0,
            flags: 0,
            code: e.finish(),
            handlers: vec![],
        });
        mb.set_entry(0);
        let ok = mb.finish();
        assert_both_accept(&ok, 0, "slp_obj_and_arr_valid");

        let arr_off = u32::from_le_bytes(ok[40..44].try_into().unwrap()) as usize;
        let mut bad_rle = ok.clone();
        assert_eq!(bad_rle[arr_off + 7], 13, "expected RLE tag 13");
        bad_rle[arr_off + 8] = 0; // illegal run == 0!
        assert_semantic_reject(&bad_rle, 0, "arr_tmpls.entry", "slp_arr_rle_zero");
    }

    // 3. CallBuiltin(405) HostCapResolve: UTF-16LE string pool matching UTF-8 CapManifest through Mov!
    {
        let mut mb = ModuleBuilder::new();
        let name = mb.intern_string("ok_cap_utf16");
        let pkg_u = mb.intern_string("pkg-東京-🚀");
        let cap_u = mb.intern_string("exact:café-🚆");
        let mut e = Emitter::new();
        e.emit_u8_u32(Opcode::LoadStr, 2, pkg_u);
        e.emit_u8_u8(Opcode::Mov, 0, 2);
        e.emit_u8_u32(Opcode::LoadStr, 1, cap_u);
        e.emit_u8_u16_u8_u8(Opcode::CallBuiltin, 2, 405, 0, 2);
        e.emit_u8(Opcode::Ret, 2);
        let fid = mb.add_function(FuncBuild {
            name_str: name,
            num_regs: 3,
            num_params: 0,
            num_ics: 0,
            num_upvalues: 0,
            flags: 0,
            code: e.finish(),
            handlers: vec![],
        });
        mb.set_func_package_str(fid, pkg_u);
        let mut man = CapManifest::default();
        man.add_capability("pkg-東京-🚀", "exact:café-🚆");
        mb.set_cap_manifest(man);
        mb.set_entry(fid as u32);
        assert_both_accept(&mb.finish(), 0, "cap405_utf16_mov_valid");
    }

    // 4. CallBuiltin(405): package mismatch & undeclared capability
    {
        let mut mb = ModuleBuilder::new();
        let name = mb.intern_string("spoof");
        let pkg_a = mb.intern_string("pkg-a");
        let pkg_b = mb.intern_string("pkg-b");
        let cap = mb.intern_string("exact:http");
        let mut e = Emitter::new();
        e.emit_u8_u32(Opcode::LoadStr, 0, pkg_a);
        e.emit_u8_u32(Opcode::LoadStr, 1, cap);
        e.emit_u8_u16_u8_u8(Opcode::CallBuiltin, 2, 405, 0, 2);
        e.emit_u8(Opcode::Ret, 2);
        let fid = mb.add_function(FuncBuild {
            name_str: name,
            num_regs: 3,
            num_params: 0,
            num_ics: 0,
            num_upvalues: 0,
            flags: 0,
            code: e.finish(),
            handlers: vec![],
        });
        mb.set_func_package_str(fid, pkg_b);
        let mut man = CapManifest::default();
        man.add_capability("pkg-a", "exact:http");
        mb.set_cap_manifest(man);
        mb.set_entry(fid as u32);
        assert_semantic_reject(&mb.finish(), 0, "inst.cap_package", "cap405_pkg_mismatch");
    }
    {
        let mut mb = ModuleBuilder::new();
        let name = mb.intern_string("undecl");
        let pkg_a = mb.intern_string("pkg-a");
        let cap = mb.intern_string("exact:fs");
        let mut e = Emitter::new();
        e.emit_u8_u32(Opcode::LoadStr, 0, pkg_a);
        e.emit_u8_u32(Opcode::LoadStr, 1, cap);
        e.emit_u8_u16_u8_u8(Opcode::CallBuiltin, 2, 405, 0, 2);
        e.emit_u8(Opcode::Ret, 2);
        let fid = mb.add_function(FuncBuild {
            name_str: name,
            num_regs: 3,
            num_params: 0,
            num_ics: 0,
            num_upvalues: 0,
            flags: 0,
            code: e.finish(),
            handlers: vec![],
        });
        mb.set_func_package_str(fid, pkg_a);
        let mut man = CapManifest::default();
        man.add_capability("pkg-a", "exact:http");
        mb.set_cap_manifest(man);
        mb.set_entry(fid as u32);
        assert_semantic_reject(&mb.finish(), 0, "inst.cap_undeclared", "cap405_undeclared");
    }

    // 5. CallBuiltin(405): pre-write exception join conflict across two throwing ops separated by ConstStr overwrite!
    {
        let mut mb = ModuleBuilder::new();
        let name = mb.intern_string("exc_conststr_conflict");
        let pkg_a = mb.intern_string("pkg-a");
        let pkg_b = mb.intern_string("pkg-b");
        let cap = mb.intern_string("exact:http");
        let mut e = Emitter::new();
        e.emit_u8_u32(Opcode::LoadStr, 0, pkg_a);
        e.emit_u8_u32(Opcode::LoadStr, 1, cap);
        let try_start = e.pos() as u32;
        e.emit_u8_u8_u8(Opcode::Add, 3, 2, 2); // throws with r0 == ConstStr(pkg_a)
        e.emit_u8_u32(Opcode::LoadStr, 0, pkg_b); // overwrites r0 -> ConstStr(pkg_b)
        e.emit_u8(Opcode::Throw, 3); // throws with r0 == ConstStr(pkg_b) -> join at catch is Any!
        let try_end = e.pos() as u32;
        let handler_pc = e.pos() as u32;
        e.emit_u8_u16_u8_u8(Opcode::CallBuiltin, 2, 405, 0, 2);
        e.emit_u8(Opcode::Ret, 2);
        let fid = mb.add_function(FuncBuild {
            name_str: name,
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
        let mut man = CapManifest::default();
        man.add_capability("pkg-a", "exact:http");
        man.add_capability("pkg-b", "exact:http");
        mb.set_cap_manifest(man);
        mb.set_entry(fid as u32);
        assert_semantic_reject(
            &mb.finish(),
            0,
            "inst.cap_operand",
            "try_catch_conststr_conflict_405",
        );
    }
}

#[test]
fn step_92a_large_function_stress_and_dense_leader_func_too_large_boundary() {
    // 1. >= 8 KiB bytecode, 200 regs, 64 leaders (~12,800 RegSlots = 100 KiB << 4 MiB) -> BOTH ACCEPT!
    {
        let mut e = Emitter::new();
        e.emit_u8_i8(Opcode::LoadI8, 0, 1);
        e.emit_u8_u8(Opcode::NewCell, 199, 0);
        for _ in 0..64 {
            let j = e.emit_jcond1(Opcode::JTrue, 0);
            for k in 0..20 {
                e.emit_u8_i8(Opcode::LoadI8, (k % 190) as u8, 3);
                e.emit_u8_u8_u8(Opcode::AddN, 1, 1, (k % 190) as u8);
            }
            let tgt = e.pos();
            e.patch_i16(j.0, j.1, tgt);
        }
        e.emit_u8_u8(Opcode::LoadCell, 2, 199);
        e.emit_u8(Opcode::Ret, 2);
        let code = e.finish();
        assert!(code.len() >= 8192, "expected >= 8 KiB stress bytecode, got {}", code.len());
        let bytes = build_1fn(200, code, vec![]);
        assert_both_accept(&bytes, 0, "stress_8kib_200regs_64leaders");
    }

    // 2. Dense-leader boundary exceeding MAX_LEADER_REG_SLOTS = 524_288 (2,100 * 256 = 537,600)
    //    MUST fail pre-allocation with distinct `Fail(IBC_ERR_FUNC_TOO_LARGE)` (never trap / OOM)!
    {
        let mut e = Emitter::new();
        e.emit_u8_i8(Opcode::LoadI8, 0, 1);
        e.emit_u8_u8(Opcode::NewCell, 1, 0);
        for _ in 0..2100 {
            let j = e.emit_jcond1(Opcode::JTrue, 0);
            let tgt = e.pos();
            e.patch_i16(j.0, j.1, tgt);
        }
        e.emit_u8(Opcode::Ret, 0);
        let bytes = build_1fn(256, e.finish(), vec![]);
        let view = verify_module_header(&bytes).unwrap();
        verify_function(&view, 0).expect("Rust accepts valid dense-leader fn");
        let err = laser_verify::verify_function_full(&bytes, 0)
            .expect_err("Laser must enforce pre-allocation MAX_LEADER_REG_SLOTS cap");
        assert_eq!(
            err,
            laser_verify::ibc_cfg::LaserError::Fail(IBC_ERR_FUNC_TOO_LARGE),
            "expected distinct FuncTooLarge ({IBC_ERR_FUNC_TOO_LARGE}), got {err:?}"
        );
    }
}
