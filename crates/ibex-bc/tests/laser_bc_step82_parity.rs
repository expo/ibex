#![cfg(feature = "laser-bc-verify")]
//! Phase 8 Step 8.2: Exhaustive 256-opcode `OPCODE_SPECS` parity and per-function 3-way classified
//! differential test suite for Laser A2 (`ibc_header` + `ibc_decode` + `ibc_cfg`, 346/346 Lean).
//!
//! Enforces two non-vacuous gates:
//! 1. **Zero silent intraprocedural accepts**: `0` `LaserUncheckedAccept` outside the explicitly
//!    enumerated deferred Phase 9+ kinds (`manifest.*`, `inst.cap_*`, `inst.closure_uninit`,
//!    `inst.upval` on `SetClosureUpval` `nuv`, and inter-procedural `UpvalDemands`
//!    `inst.cell_type`/`inst.upval_type`/`inst.cell_escape`).
//! 2. **Zero unexplained conservative rejects**: `0` unexplained `LaserConservativeReject` on
//!    valid intraprocedural fixtures (with paired positive + negative tests for every repaired rule).

use ibex_bc::format::{Emitter, ExceptionHandler, FuncBuild, ModuleBuilder};
use ibex_bc::laser_verify;
use ibex_bc::manifest::CapManifest;
use ibex_bc::opcode::Opcode;
use ibex_bc::spec::{OPCODE_SPECS, OperandKind};
use ibex_bc::verify::{verify_function, verify_module_header};

/// Mirrors `ibex_bc::verify_types::op_can_throw_catchable` exactly so any drift fails the
/// exhaustive 256-opcode parity test.
fn expected_can_throw_catchable(op: Opcode) -> bool {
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

#[test]
fn step_82_exhaustive_256_opcode_specs_parity_against_laser_rom() {
    let mut by_byte = [None; 256];
    for spec in OPCODE_SPECS {
        assert!(
            by_byte[spec.byte as usize].is_none(),
            "duplicate opcode byte 0x{:02x}",
            spec.byte
        );
        by_byte[spec.byte as usize] = Some(*spec);
    }

    let mut valid_count = 0usize;
    for byte in 0u32..256u32 {
        let desc = laser_verify::lookup_opcode_desc(byte)
            .expect("lookup_opcode_desc must never fail for 0..256");
        let Some(spec) = by_byte[byte as usize] else {
            assert_eq!(
                desc, 0,
                "unused opcode byte 0x{byte:02x} must have desc == 0 in OPCODE_ROM"
            );
            continue;
        };
        valid_count += 1;

        let got_len = desc & 0xF;
        let got_term = ((desc >> 4) & 1) != 0;
        let got_rmask = (desc >> 5) & 0x3F;
        let got_e1k = (desc >> 11) & 0x1F;
        let got_e1o = (desc >> 16) & 0x7;
        let got_e2k = (desc >> 19) & 0x1F;
        let got_e2o = (desc >> 24) & 0x7;
        let got_dst_write = ((desc >> 27) & 1) != 0;
        let got_dst_read = ((desc >> 28) & 1) != 0;
        let got_can_throw = ((desc >> 29) & 1) != 0;

        let mut exp_rmask = 0u32;
        let mut exp_extras: Vec<(u32, u32)> = Vec::new();
        let mut exp_dst_write = false;
        let mut exp_dst_read = false;
        for opnd in spec.operands {
            let off = opnd.byte_offset as u32;
            match opnd.kind {
                OperandKind::RegDst
                | OperandKind::RegSrc
                | OperandKind::RegInOut
                | OperandKind::RegCell
                | OperandKind::RegClosure => {
                    assert!((1..=6).contains(&off), "reg offset out of ROM range");
                    exp_rmask |= 1u32 << (off - 1);
                    if off == 1 {
                        if matches!(opnd.kind, OperandKind::RegDst | OperandKind::RegInOut) {
                            exp_dst_write = true;
                        }
                        if matches!(
                            opnd.kind,
                            OperandKind::RegSrc
                                | OperandKind::RegInOut
                                | OperandKind::RegCell
                                | OperandKind::RegClosure
                        ) {
                            exp_dst_read = true;
                        }
                    }
                }
                OperandKind::CallBase => exp_extras.push((1, off)),
                OperandKind::BuiltinBase => exp_extras.push((2, off)),
                OperandKind::ConstU16 => exp_extras.push((3, off)),
                OperandKind::StrU8 | OperandKind::AtomU8 => exp_extras.push((4, off)),
                OperandKind::StrU16 | OperandKind::AtomU16 => exp_extras.push((5, off)),
                OperandKind::StrU32 => exp_extras.push((6, off)),
                OperandKind::ObjTmplU8 => exp_extras.push((7, off)),
                OperandKind::ObjTmplU16 => exp_extras.push((8, off)),
                OperandKind::ArrTmplU8 => exp_extras.push((9, off)),
                OperandKind::ArrTmplU16 => exp_extras.push((10, off)),
                OperandKind::FuncU8 => exp_extras.push((11, off)),
                OperandKind::FuncU16 => exp_extras.push((12, off)),
                OperandKind::IcU8 => exp_extras.push((13, off)),
                OperandKind::UpvalU8 => exp_extras.push((14, off)),
                OperandKind::Rel8 => exp_extras.push((15, off)),
                OperandKind::Rel16 => exp_extras.push((16, off)),
                OperandKind::Rel32 => exp_extras.push((17, off)),
                OperandKind::U8
                | OperandKind::I8
                | OperandKind::U16
                | OperandKind::I16
                | OperandKind::I32 => {}
            }
        }
        assert!(exp_extras.len() <= 2, "more than 2 extras for {}", spec.name);
        let (exp_e1k, exp_e1o) = exp_extras.first().copied().unwrap_or((0, 0));
        let (exp_e2k, exp_e2o) = exp_extras.get(1).copied().unwrap_or((0, 0));

        assert_eq!(got_len, spec.byte_len as u32, "byte_len mismatch for 0x{byte:02x} {}", spec.name);
        assert_eq!(got_term, spec.flags.terminator, "terminator mismatch for 0x{byte:02x} {}", spec.name);
        assert_eq!(got_rmask, exp_rmask, "reg_mask mismatch for 0x{byte:02x} {}", spec.name);
        assert_eq!((got_e1k, got_e1o), (exp_e1k, exp_e1o), "extra1 mismatch for 0x{byte:02x} {}", spec.name);
        assert_eq!((got_e2k, got_e2o), (exp_e2k, exp_e2o), "extra2 mismatch for 0x{byte:02x} {}", spec.name);
        assert_eq!(got_dst_write, exp_dst_write, "dst_write bit 27 mismatch for 0x{byte:02x} {}", spec.name);
        assert_eq!(got_dst_read, exp_dst_read, "dst_read bit 28 mismatch for 0x{byte:02x} {}", spec.name);
        assert_eq!(
            got_can_throw,
            expected_can_throw_catchable(spec.op),
            "can_throw bit 29 mismatch for 0x{byte:02x} {}",
            spec.name
        );
    }
    assert_eq!(valid_count, OPCODE_SPECS.len());
    // Out-of-range opcode byte must also cleanly return 0.
    assert_eq!(laser_verify::lookup_opcode_desc(256).unwrap(), 0);
}

#[derive(Copy, Clone, Debug, Eq, PartialEq)]
enum DiffOutcome {
    BothAccept,
    BothReject,
    LaserConservativeReject,
    LaserUncheckedAccept,
}

#[derive(Copy, Clone, Debug, Eq, PartialEq)]
enum DeferredGap {
    /// Intraprocedural (Steps 8.2 + 9.2a) — MUST agree with Rust (0 silent accepts, 0 unexplained conservative rejects!).
    None,
    /// Deferred Phase 10 (`9.2b`): per-closure `cell_init` bitset (`inst.closure_uninit`).
    ClosureUninit92b,
    /// Deferred Phase 10 (`9.2b`): inter-procedural `UpvalDemands` (`GetUpval` + `LoadCell`/`StoreCell` or cross-fn cell/value demand).
    InterprocUpvalDemands,
}

struct Case {
    name: &'static str,
    bytes: Vec<u8>,
    func_id: u32,
    expected_rust_err: Option<&'static str>,
    deferred: DeferredGap,
}

fn build_1fn(num_regs: u16, num_upvalues: u16, code: Vec<u8>, handlers: Vec<ExceptionHandler>) -> Vec<u8> {
    let mut mb = ModuleBuilder::new();
    let s = mb.intern_string("main");
    let fid = mb.add_function(FuncBuild {
        name_str: s,
        num_regs,
        num_params: 0,
        num_ics: 0,
        num_upvalues,
        flags: 0,
        code,
        handlers,
    });
    mb.set_entry(fid as u32);
    mb.finish()
}

fn build_2fn(child_regs: u16, child_upvals: u16, child_code: Vec<u8>) -> Vec<u8> {
    let mut mb = ModuleBuilder::new();
    let sm = mb.intern_string("main");
    let sc = mb.intern_string("child");
    let mut em = Emitter::new();
    em.emit0(Opcode::RetUndef);
    let mid = mb.add_function(FuncBuild {
        name_str: sm,
        num_regs: 1,
        num_params: 0,
        num_ics: 0,
        num_upvalues: 0,
        flags: 0,
        code: em.finish(),
        handlers: vec![],
    });
    let _cid = mb.add_function(FuncBuild {
        name_str: sc,
        num_regs: child_regs,
        num_params: 0,
        num_ics: 0,
        num_upvalues: child_upvals,
        flags: 0,
        code: child_code,
        handlers: vec![],
    });
    mb.set_entry(mid as u32);
    mb.finish()
}

fn build_closure_pair(outer_builder: impl FnOnce(&mut Emitter, u16)) -> Vec<u8> {
    let mut mb = ModuleBuilder::new();
    let si = mb.intern_string("inner");
    let so = mb.intern_string("outer");
    let mut ei = Emitter::new();
    ei.emit_u8_u8(Opcode::GetUpval, 0, 0);
    ei.emit_u8_u8(Opcode::LoadCell, 1, 0);
    ei.emit_u8(Opcode::Ret, 1);
    let inner = mb.add_function(FuncBuild {
        name_str: si,
        num_regs: 2,
        num_params: 0,
        num_ics: 0,
        num_upvalues: 1,
        flags: 0,
        code: ei.finish(),
        handlers: vec![],
    });
    let mut eo = Emitter::new();
    outer_builder(&mut eo, inner);
    let outer = mb.add_function(FuncBuild {
        name_str: so,
        num_regs: 4,
        num_params: 0,
        num_ics: 0,
        num_upvalues: 0,
        flags: 0,
        code: eo.finish(),
        handlers: vec![],
    });
    mb.set_entry(outer as u32);
    mb.finish()
}

#[test]
fn step_82_per_function_three_way_classified_differential_suite() {
    let mut cases: Vec<Case> = Vec::new();

    // =========================================================================
    // A. PAIRED POSITIVE + NEGATIVE REGRESSION TESTS FOR EVERY REPAIRED RULE
    // =========================================================================

    // 1a. High register (> r63): r70 holds Cell -> Ret r70 MUST reject!
    {
        let mut e = Emitter::new();
        e.emit_u8_i8(Opcode::LoadI8, 68, 7);
        e.emit_u8_u8(Opcode::NewCell, 70, 68);
        e.emit_u8(Opcode::Ret, 70);
        cases.push(Case {
            name: "neg_r70_cell_escape_ret",
            bytes: build_1fn(128, 0, e.finish(), vec![]),
            func_id: 0,
            expected_rust_err: Some("inst.cell_escape"),
            deferred: DeferredGap::None,
        });
    }
    // 1b. High register (> r63): r70 holds Cell -> LoadCell r71, r70; Ret r71 MUST accept!
    {
        let mut e = Emitter::new();
        e.emit_u8_i8(Opcode::LoadI8, 68, 7);
        e.emit_u8_u8(Opcode::NewCell, 70, 68);
        e.emit_u8_u8(Opcode::LoadCell, 71, 70);
        e.emit_u8(Opcode::Ret, 71);
        cases.push(Case {
            name: "pos_r70_cell_load_and_ret",
            bytes: build_1fn(128, 0, e.finish(), vec![]),
            func_id: 0,
            expected_rust_err: None,
            deferred: DeferredGap::None,
        });
    }
    // 1c. Highest register r255 holds Cell -> Mov r254, r255; Ret r254 MUST reject!
    {
        let mut e = Emitter::new();
        e.emit_u8_i8(Opcode::LoadI8, 253, 9);
        e.emit_u8_u8(Opcode::NewCell, 255, 253);
        e.emit_u8_u8(Opcode::Mov, 254, 255);
        e.emit_u8(Opcode::Ret, 254);
        cases.push(Case {
            name: "neg_r255_mov_r254_cell_escape",
            bytes: build_1fn(256, 0, e.finish(), vec![]),
            func_id: 0,
            expected_rust_err: Some("inst.cell_escape"),
            deferred: DeferredGap::None,
        });
    }
    // 1d. High register r200 PutOwnBySlot on NewObject -> positive & negative!
    {
        let mut e = Emitter::new();
        e.emit_u8_u8(Opcode::NewObject, 200, 1);
        e.emit_u8_i8(Opcode::LoadI8, 201, 42);
        e.emit_u8_u8_u8(Opcode::PutOwnBySlot, 200, 0, 201);
        e.emit_u8(Opcode::Ret, 200);
        cases.push(Case {
            name: "pos_r200_put_own_by_slot_valid_obj",
            bytes: build_1fn(210, 0, e.finish(), vec![]),
            func_id: 0,
            expected_rust_err: None,
            deferred: DeferredGap::None,
        });
    }
    {
        let mut e = Emitter::new();
        e.emit_u8_i8(Opcode::LoadI8, 200, 1);
        e.emit_u8_i8(Opcode::LoadI8, 201, 42);
        e.emit_u8_u8_u8(Opcode::PutOwnBySlot, 200, 0, 201);
        e.emit_u8(Opcode::Ret, 200);
        cases.push(Case {
            name: "neg_r200_put_own_by_slot_non_obj",
            bytes: build_1fn(210, 0, e.finish(), vec![]),
            func_id: 0,
            expected_rust_err: Some("inst.object_type"),
            deferred: DeferredGap::None,
        });
    }

    // 2a. IterNext & IterNext8 done branch preserves Cell in dst (`pass12_verify.rs`) -> REJECT!
    for use_short in [false, true] {
        let mut e = Emitter::new();
        e.emit_u8_i8(Opcode::LoadI8, 1, 7);
        e.emit_u8_u8(Opcode::NewCell, 0, 1);
        e.emit_u8_u16(Opcode::NewArray, 2, 0);
        e.emit_u8_u8(Opcode::IterOpen, 2, 2);
        let iter_pc = e.pos();
        if use_short {
            e.emit_raw(&[Opcode::IterNext8 as u8, 0, 2, 1, 0]);
        } else {
            e.emit_raw(&[Opcode::IterNext as u8, 0, 2, 1, 0, 0]);
        }
        e.emit_u8_i8(Opcode::LoadI8, 0, 1);
        e.emit_u8(Opcode::Ret, 0);
        let done_pc = e.pos();
        let rel = (done_pc - iter_pc) as isize;
        let mut code = e.finish();
        if use_short {
            code[iter_pc + 4] = (rel as i8) as u8;
        } else {
            let b = (rel as i16).to_le_bytes();
            code[iter_pc + 4] = b[0];
            code[iter_pc + 5] = b[1];
        }
        code.push(Opcode::Ret as u8);
        code.push(0);
        cases.push(Case {
            name: if use_short {
                "neg_iter_next8_done_branch_cell_escape"
            } else {
                "neg_iter_next_done_branch_cell_escape"
            },
            bytes: build_2fn(3, 0, code),
            func_id: 1,
            expected_rust_err: Some("inst.cell_escape"),
            deferred: DeferredGap::None,
        });
    }
    // 2b. IterNext fallthrough (`not done`) overwrites `dst` with JS value, while `done` returns r1 -> ACCEPT!
    {
        let mut e = Emitter::new();
        e.emit_u8_i8(Opcode::LoadI8, 1, 7);
        e.emit_u8_u8(Opcode::NewCell, 0, 1);
        e.emit_u8_u16(Opcode::NewArray, 2, 0);
        e.emit_u8_u8(Opcode::IterOpen, 2, 2);
        let iter_pc = e.pos();
        e.emit_raw(&[Opcode::IterNext as u8, 0, 2, 1, 0, 0]);
        // Fallthrough: r0 was overwritten by IterNext with JS value -> Ret r0 is valid!
        e.emit_u8(Opcode::Ret, 0);
        let done_pc = e.pos();
        let rel = (done_pc - iter_pc) as isize;
        let mut code = e.finish();
        let b = (rel as i16).to_le_bytes();
        code[iter_pc + 4] = b[0];
        code[iter_pc + 5] = b[1];
        // Done branch returns r1 (JS value), NOT r0 (still Cell) -> valid!
        code.push(Opcode::Ret as u8);
        code.push(1);
        cases.push(Case {
            name: "pos_iter_next_fallthrough_clears_dst_done_returns_js",
            bytes: build_2fn(3, 0, code),
            func_id: 1,
            expected_rust_err: None,
            deferred: DeferredGap::None,
        });
    }

    // 3a. PutById / ArrayPush / PutByVal / IncAndJLessN read-only r1 Cell escape -> REJECT!
    {
        let mut mb = ModuleBuilder::new();
        let s_main = mb.intern_string("main");
        let s_prop = mb.intern_string("p");
        let mut e = Emitter::new();
        e.emit_u8_i8(Opcode::LoadI8, 1, 1);
        e.emit_u8_u8(Opcode::NewCell, 0, 1);
        // PutById r0 (Cell!), r1, atom=s_prop, ic=0 -> reads r0!
        e.emit_raw(&[
            Opcode::PutById as u8,
            0,
            1,
            s_prop as u8,
            (s_prop >> 8) as u8,
            0,
        ]);
        e.emit_u8(Opcode::Ret, 1);
        mb.add_function(FuncBuild {
            name_str: s_main,
            num_regs: 2,
            num_params: 0,
            num_ics: 1,
            num_upvalues: 0,
            flags: 0,
            code: e.finish(),
            handlers: vec![],
        });
        mb.set_entry(0);
        cases.push(Case {
            name: "neg_put_by_id_r1_cell_escape",
            bytes: mb.finish(),
            func_id: 0,
            expected_rust_err: Some("inst.cell_escape"),
            deferred: DeferredGap::None,
        });
    }
    // 3b. PutById on normal object with Cell in unused r2 -> ACCEPT!
    {
        let mut mb = ModuleBuilder::new();
        let s_main = mb.intern_string("main");
        let s_prop = mb.intern_string("p");
        let mut e = Emitter::new();
        e.emit_u8_u8(Opcode::NewObject, 0, 1);
        e.emit_u8_i8(Opcode::LoadI8, 1, 1);
        e.emit_u8_u8(Opcode::NewCell, 2, 1);
        e.emit_raw(&[
            Opcode::PutById as u8,
            0,
            1,
            s_prop as u8,
            (s_prop >> 8) as u8,
            0,
        ]);
        e.emit_u8(Opcode::Ret, 0);
        mb.add_function(FuncBuild {
            name_str: s_main,
            num_regs: 3,
            num_params: 0,
            num_ics: 1,
            num_upvalues: 0,
            flags: 0,
            code: e.finish(),
            handlers: vec![],
        });
        mb.set_entry(0);
        cases.push(Case {
            name: "pos_put_by_id_valid_obj_with_live_cell_elsewhere",
            bytes: mb.finish(),
            func_id: 0,
            expected_rust_err: None,
            deferred: DeferredGap::None,
        });
    }
    // 3c. PutById does NOT clear Cell in r0? Already rejected above. What about PutById on Object preserving Object?
    //     PutById r0(Obj), r1(val) then PutOwnBySlot r0, 0, r1 MUST STILL ACCEPT! (Tests bit-27 dst_write == 0!)
    {
        let mut mb = ModuleBuilder::new();
        let s_main = mb.intern_string("main");
        let s_prop = mb.intern_string("p");
        let mut e = Emitter::new();
        e.emit_u8_u8(Opcode::NewObject, 0, 1);
        e.emit_u8_i8(Opcode::LoadI8, 1, 7);
        e.emit_raw(&[
            Opcode::PutById as u8,
            0,
            1,
            s_prop as u8,
            (s_prop >> 8) as u8,
            0,
        ]);
        // r0 MUST still be Object because PutById does not overwrite r0!
        e.emit_u8_u8_u8(Opcode::PutOwnBySlot, 0, 0, 1);
        e.emit_u8(Opcode::Ret, 0);
        mb.add_function(FuncBuild {
            name_str: s_main,
            num_regs: 2,
            num_params: 0,
            num_ics: 1,
            num_upvalues: 0,
            flags: 0,
            code: e.finish(),
            handlers: vec![],
        });
        mb.set_entry(0);
        cases.push(Case {
            name: "pos_put_by_id_preserves_object_type_in_r1",
            bytes: mb.finish(),
            func_id: 0,
            expected_rust_err: None,
            deferred: DeferredGap::None,
        });
    }
    // 3d. ArrayPush with Cell in r1 (arr) -> REJECT!
    {
        let mut e = Emitter::new();
        e.emit_u8_i8(Opcode::LoadI8, 1, 5);
        e.emit_u8_u8(Opcode::NewCell, 0, 1);
        e.emit_u8_u8(Opcode::ArrayPush, 0, 1);
        e.emit_u8(Opcode::Ret, 1);
        cases.push(Case {
            name: "neg_array_push_r1_cell_escape",
            bytes: build_1fn(2, 0, e.finish(), vec![]),
            func_id: 0,
            expected_rust_err: Some("inst.cell_escape"),
            deferred: DeferredGap::None,
        });
    }
    // 3e. IncAndJLessN with Cell in r1 (RegInOut) -> REJECT!
    {
        let mut e = Emitter::new();
        e.emit_u8_i8(Opcode::LoadI8, 1, 10);
        e.emit_u8_u8(Opcode::NewCell, 0, 1);
        let (j_start, j_patch) = e.emit_jcond2(Opcode::IncAndJLessN, 0, 1);
        let tgt = e.pos();
        e.patch_i16(j_start, j_patch, tgt);
        e.emit_u8(Opcode::Ret, 1);
        cases.push(Case {
            name: "neg_inc_and_jless_n_r1_cell_escape",
            bytes: build_1fn(2, 0, e.finish(), vec![]),
            func_id: 0,
            expected_rust_err: Some("inst.cell_escape"),
            deferred: DeferredGap::None,
        });
    }
    // 3f. IncDec (0xA3) with Cell in r2 -> REJECT, with int in r2 -> ACCEPT!
    {
        let mut e = Emitter::new();
        e.emit_u8_i8(Opcode::LoadI8, 0, 1);
        e.emit_u8_u8(Opcode::NewCell, 1, 0);
        e.emit_raw(&[Opcode::IncDec as u8, 2, 1, 1]);
        e.emit_u8(Opcode::Ret, 2);
        cases.push(Case {
            name: "neg_inc_dec_cell_escape",
            bytes: build_1fn(3, 0, e.finish(), vec![]),
            func_id: 0,
            expected_rust_err: Some("inst.cell_escape"),
            deferred: DeferredGap::None,
        });
    }
    {
        let mut e = Emitter::new();
        e.emit_u8_i8(Opcode::LoadI8, 0, 1);
        e.emit_u8_u8(Opcode::NewCell, 1, 0);
        e.emit_raw(&[Opcode::IncDec as u8, 2, 0, 1]);
        e.emit_u8(Opcode::Ret, 2);
        cases.push(Case {
            name: "pos_inc_dec_valid_int",
            bytes: build_1fn(3, 0, e.finish(), vec![]),
            func_id: 0,
            expected_rust_err: None,
            deferred: DeferredGap::None,
        });
    }

    // 4a. Frame-window cell escape: NewRestArray (`start..num_regs`) -> neg & pos!
    {
        let mut e = Emitter::new();
        e.emit_u8_i8(Opcode::LoadI8, 0, 1);
        e.emit_u8_u8(Opcode::NewCell, 2, 0);
        e.emit_u8_u8(Opcode::NewRestArray, 1, 0); // start=0 covers r2 (Cell)
        e.emit_u8(Opcode::Ret, 1);
        cases.push(Case {
            name: "neg_new_rest_array_window_cell_escape",
            bytes: build_1fn(3, 0, e.finish(), vec![]),
            func_id: 0,
            expected_rust_err: Some("inst.cell_escape"),
            deferred: DeferredGap::None,
        });
    }
    {
        let mut e = Emitter::new();
        e.emit_u8_i8(Opcode::LoadI8, 0, 1);
        e.emit_u8_u8(Opcode::NewCell, 0, 0); // r0 is Cell, start=1 only covers r1..r3!
        e.emit_u8_u8(Opcode::NewRestArray, 1, 1);
        e.emit_u8(Opcode::Ret, 1);
        cases.push(Case {
            name: "pos_new_rest_array_cell_below_start",
            bytes: build_1fn(3, 0, e.finish(), vec![]),
            func_id: 0,
            expected_rust_err: None,
            deferred: DeferredGap::None,
        });
    }
    // 4b. Frame-window cell escape: Call (`base..base+2+argc`) -> neg & pos!
    {
        let mut e = Emitter::new();
        e.emit_u8_i8(Opcode::LoadI8, 0, 1);
        e.emit_u8_u8(Opcode::NewCell, 3, 0); // arg0 at base(1)+2 = r3 is Cell!
        e.emit_u8_u8_u8(Opcode::Call, 0, 1, 1); // window 1..4 covers r3!
        e.emit_u8(Opcode::Ret, 0);
        cases.push(Case {
            name: "neg_call_window_arg_cell_escape",
            bytes: build_1fn(5, 0, e.finish(), vec![]),
            func_id: 0,
            expected_rust_err: Some("inst.cell_escape"),
            deferred: DeferredGap::None,
        });
    }
    {
        let mut e = Emitter::new();
        e.emit_u8_i8(Opcode::LoadI8, 0, 1);
        e.emit_u8_u8(Opcode::NewCell, 4, 0); // r4 is outside window 1..4
        e.emit_u8_u8_u8(Opcode::Call, 0, 1, 1);
        e.emit_u8(Opcode::Ret, 0);
        cases.push(Case {
            name: "pos_call_window_cell_outside_window",
            bytes: build_1fn(5, 0, e.finish(), vec![]),
            func_id: 0,
            expected_rust_err: None,
            deferred: DeferredGap::None,
        });
    }
    // 4c. CallBuiltin(415) (`CallSuperForward`, `0..num_regs`) -> neg & pos!
    {
        let mut e = Emitter::new();
        e.emit_u8_i8(Opcode::LoadI8, 0, 1);
        e.emit_u8_i8(Opcode::LoadI8, 1, 2);
        e.emit_u8_u8(Opcode::NewCell, 2, 0);
        e.emit_u8_u16_u8_u8(Opcode::CallBuiltin, 3, 415, 0, 2);
        e.emit_u8(Opcode::Ret, 3);
        cases.push(Case {
            name: "neg_call_builtin_415_frame_cell_escape",
            bytes: build_1fn(4, 0, e.finish(), vec![]),
            func_id: 0,
            expected_rust_err: Some("inst.cell_escape"),
            deferred: DeferredGap::None,
        });
    }
    {
        let mut e = Emitter::new();
        e.emit_u8_i8(Opcode::LoadI8, 0, 1);
        e.emit_u8_i8(Opcode::LoadI8, 1, 2);
        e.emit_u8_u8(Opcode::NewCell, 2, 0);
        e.emit_u8_i8(Opcode::LoadI8, 2, 0); // overwrite cell before CallBuiltin(415)
        e.emit_u8_u16_u8_u8(Opcode::CallBuiltin, 3, 415, 0, 2);
        e.emit_u8(Opcode::Ret, 3);
        cases.push(Case {
            name: "pos_call_builtin_415_clean_frame",
            bytes: build_1fn(4, 0, e.finish(), vec![]),
            func_id: 0,
            expected_rust_err: None,
            deferred: DeferredGap::None,
        });
    }
    // 4d. Regular CallBuiltin arg window (`base..base+argc`) -> neg!
    {
        let mut e = Emitter::new();
        e.emit_u8_i8(Opcode::LoadI8, 0, 1);
        e.emit_u8_u8(Opcode::NewCell, 1, 0);
        e.emit_u8_u16_u8_u8(Opcode::CallBuiltin, 2, 16, 1, 1); // ObjectFreeze(r1=Cell)
        e.emit_u8(Opcode::Ret, 2);
        cases.push(Case {
            name: "neg_call_builtin_arg_cell_escape",
            bytes: build_1fn(3, 0, e.finish(), vec![]),
            func_id: 0,
            expected_rust_err: Some("inst.cell_escape"),
            deferred: DeferredGap::None,
        });
    }

    // 5a. Exception-handler CFG edges: catch reads Cell created before Throw -> REJECT (cell escape)!
    {
        let mut e = Emitter::new();
        e.emit_u8_i8(Opcode::LoadI8, 0, 1);
        e.emit_u8_u8(Opcode::NewCell, 1, 0);
        let try_start = e.pos() as u32;
        e.emit_u8(Opcode::Throw, 0);
        let try_end = e.pos() as u32;
        let handler_pc = e.pos() as u32;
        e.emit_u8(Opcode::Ret, 1); // r1 is Cell on catch edge -> REJECT!
        cases.push(Case {
            name: "neg_try_catch_cell_escape_into_handler",
            bytes: build_1fn(
                3,
                0,
                e.finish(),
                vec![ExceptionHandler {
                    try_start,
                    try_end,
                    handler_pc,
                    exc_reg: 2,
                    pad: 0,
                }],
            ),
            func_id: 0,
            expected_rust_err: Some("inst.cell_escape"),
            deferred: DeferredGap::None,
        });
    }
    // 5b. Exception-handler CFG edges: catch reads r1 that becomes Cell only AFTER Throw (`verify_tests.rs:1149`) -> REJECT!
    {
        let mut e = Emitter::new();
        let try_start = e.pos() as u32;
        e.emit_u8_i8(Opcode::LoadI8, 0, 1);
        e.emit_u8(Opcode::Throw, 0);
        e.emit_u8_u8(Opcode::NewCell, 1, 0);
        let try_end = e.pos() as u32;
        let handler_pc = e.pos() as u32;
        e.emit_u8_u8(Opcode::LoadCell, 2, 1);
        e.emit_u8(Opcode::Ret, 2);
        cases.push(Case {
            name: "neg_try_catch_load_cell_before_new_cell",
            bytes: build_1fn(
                3,
                0,
                e.finish(),
                vec![ExceptionHandler {
                    try_start,
                    try_end,
                    handler_pc,
                    exc_reg: 0,
                    pad: 0,
                }],
            ),
            func_id: 0,
            expected_rust_err: Some("inst.cell_type"),
            deferred: DeferredGap::None,
        });
    }
    // 5c. Exception-handler CFG edges: exc_reg overwrites Cell with caught JS exception -> Ret exc_reg ACCEPT!
    {
        let mut e = Emitter::new();
        e.emit_u8_i8(Opcode::LoadI8, 0, 1);
        e.emit_u8_u8(Opcode::NewCell, 1, 0);
        let try_start = e.pos() as u32;
        e.emit_u8(Opcode::Throw, 0);
        let try_end = e.pos() as u32;
        let handler_pc = e.pos() as u32;
        // exc_reg == 1 clears Cell in r1 on handler entry -> Ret r1 is VALID!
        e.emit_u8(Opcode::Ret, 1);
        cases.push(Case {
            name: "pos_try_catch_exc_reg_clears_cell",
            bytes: build_1fn(
                2,
                0,
                e.finish(),
                vec![ExceptionHandler {
                    try_start,
                    try_end,
                    handler_pc,
                    exc_reg: 1,
                    pad: 0,
                }],
            ),
            func_id: 0,
            expected_rust_err: None,
            deferred: DeferredGap::None,
        });
    }

    // =========================================================================
    // B. EXISTING `verify_tests.rs` & `pass12_verify.rs` CORPUS COVERAGE
    // =========================================================================

    // Cell / Object / Closure / Entry-upvals basic rejections (`verify_tests.rs:21-81`)
    {
        let mut e = Emitter::new();
        e.emit_u8_i8(Opcode::LoadI8, 0, 42);
        e.emit_u8_u8(Opcode::LoadCell, 1, 0);
        e.emit_u8(Opcode::Ret, 1);
        cases.push(Case {
            name: "vt_load_cell_on_int",
            bytes: build_1fn(2, 0, e.finish(), vec![]),
            func_id: 0,
            expected_rust_err: Some("inst.cell_type"),
            deferred: DeferredGap::None,
        });
    }
    {
        let mut e = Emitter::new();
        e.emit_u8_i8(Opcode::LoadI8, 0, 7);
        e.emit_u8_u8(Opcode::StoreCell, 0, 0);
        e.emit_u8(Opcode::Ret, 0);
        cases.push(Case {
            name: "vt_store_cell_on_int",
            bytes: build_1fn(2, 0, e.finish(), vec![]),
            func_id: 0,
            expected_rust_err: Some("inst.cell_type"),
            deferred: DeferredGap::None,
        });
    }
    {
        let mut e = Emitter::new();
        e.emit_u8_i8(Opcode::LoadI8, 0, 1);
        e.emit_u8_u8_u8(Opcode::SetClosureUpval, 0, 0, 0);
        e.emit_u8(Opcode::Ret, 0);
        cases.push(Case {
            name: "vt_set_closure_upval_on_int",
            bytes: build_1fn(2, 0, e.finish(), vec![]),
            func_id: 0,
            expected_rust_err: Some("inst.closure_type"),
            deferred: DeferredGap::None,
        });
    }
    {
        let mut e = Emitter::new();
        e.emit_u8_i8(Opcode::LoadI8, 0, 1);
        e.emit_u8_u8_u8(Opcode::PutOwnBySlot, 0, 0, 0);
        e.emit_u8(Opcode::Ret, 0);
        cases.push(Case {
            name: "vt_put_own_by_slot_on_int",
            bytes: build_1fn(2, 0, e.finish(), vec![]),
            func_id: 0,
            expected_rust_err: Some("inst.object_type"),
            deferred: DeferredGap::None,
        });
    }
    {
        let mut e = Emitter::new();
        e.emit_u8_u8(Opcode::GetUpval, 0, 0);
        e.emit_u8(Opcode::Ret, 0);
        cases.push(Case {
            name: "vt_entry_fn_declares_upvalues",
            bytes: build_1fn(1, 1, e.finish(), vec![]),
            func_id: 0,
            expected_rust_err: Some("func.entry_upvals"),
            deferred: DeferredGap::None,
        });
    }

    // Pass 12 upval / GetUpvals wrap bugs (`pass12_verify.rs:80-106`)
    {
        let mut e = Emitter::new();
        e.emit0(Opcode::RetUndef);
        cases.push(Case {
            name: "p12_num_upvalues_256",
            bytes: build_2fn(2, 256, e.finish()),
            func_id: 1,
            expected_rust_err: Some("func.upvals"),
            deferred: DeferredGap::None,
        });
    }
    {
        let mut e = Emitter::new();
        e.emit_u8_u8_u8(Opcode::GetUpvals, 0, 250, 10);
        e.emit0(Opcode::RetUndef);
        cases.push(Case {
            name: "p12_get_upvals_start_wrap",
            bytes: build_2fn(16, 255, e.finish()),
            func_id: 1,
            expected_rust_err: Some("inst.upval"),
            deferred: DeferredGap::None,
        });
    }
    {
        let mut e = Emitter::new();
        e.emit_u8_u8_u8(Opcode::GetUpvals, 250, 0, 10);
        e.emit0(Opcode::RetUndef);
        cases.push(Case {
            name: "p12_get_upvals_dst_wrap",
            bytes: build_2fn(255, 16, e.finish()),
            func_id: 1,
            expected_rust_err: Some("inst.reg"),
            deferred: DeferredGap::None,
        });
    }

    // Aristotle counterexamples (`verify_tests.rs:183-251`)
    {
        let mut e = Emitter::new();
        e.emit_u8_i8(Opcode::LoadI8, 0, 1);
        let handler_pc = e.pos() as u32;
        e.emit_u8(Opcode::Ret, 0);
        cases.push(Case {
            name: "vt_aristotle_exc_mid_instruction",
            bytes: build_1fn(
                1,
                0,
                e.finish(),
                vec![ExceptionHandler {
                    try_start: 0,
                    try_end: 1,
                    handler_pc,
                    exc_reg: 0,
                    pad: 0,
                }],
            ),
            func_id: 0,
            expected_rust_err: Some("func.exc"),
            deferred: DeferredGap::None,
        });
    }
    {
        let mut e = Emitter::new();
        e.emit_u8_i8(Opcode::LoadI8, 0, 1);
        e.emit_u8(Opcode::Ret, 0);
        let mut b = build_1fn(1, 0, e.finish(), vec![]);
        b[56..60].copy_from_slice(&0u32.to_le_bytes());
        cases.push(Case {
            name: "vt_aristotle_code_exceeds_header_code_len",
            bytes: b,
            func_id: 0,
            expected_rust_err: Some("func.code"),
            deferred: DeferredGap::None,
        });
    }
    {
        let mut mb = ModuleBuilder::new();
        let mut e = Emitter::new();
        e.emit0(Opcode::RetUndef);
        mb.add_function(FuncBuild {
            name_str: 1_000_000,
            num_regs: 1,
            num_params: 0,
            num_ics: 0,
            num_upvalues: 0,
            flags: 0,
            code: e.finish(),
            handlers: vec![],
        });
        cases.push(Case {
            name: "vt_aristotle_name_str_oob",
            bytes: mb.finish(),
            func_id: 0,
            expected_rust_err: Some("func.name_str"),
            deferred: DeferredGap::None,
        });
    }

    // Forbidden CallBuiltin IDs + PutOwnBySlot non-objects (`verify_tests.rs:311-388`)
    for (bid, argc) in [(7u16, 0u8), (160, 0), (459, 0), (555, 0), (557, 0), (333, 0), (16, 0), (405, 1)] {
        let mut e = Emitter::new();
        e.emit_u8_u16_u8_u8(Opcode::CallBuiltin, 0, bid, 0, argc);
        e.emit_u8(Opcode::Ret, 0);
        cases.push(Case {
            name: "vt_forbidden_builtin",
            bytes: build_1fn(3, 0, e.finish(), vec![]),
            func_id: 0,
            expected_rust_err: Some("inst.forbidden_builtin"),
            deferred: DeferredGap::None,
        });
    }
    {
        let mut e = Emitter::new();
        e.emit_u8(Opcode::LoadGlobal, 0);
        e.emit_u8_i8(Opcode::LoadI8, 1, 1);
        e.emit_u8_u8_u8(Opcode::PutOwnBySlot, 0, 0, 1);
        e.emit_u8(Opcode::Ret, 0);
        cases.push(Case {
            name: "vt_put_own_by_slot_load_global",
            bytes: build_1fn(2, 0, e.finish(), vec![]),
            func_id: 0,
            expected_rust_err: Some("inst.object_type"),
            deferred: DeferredGap::None,
        });
    }
    {
        let mut e = Emitter::new();
        e.emit_u8_u16(Opcode::NewArray, 0, 2);
        e.emit_u8_i8(Opcode::LoadI8, 1, 1);
        e.emit_u8_u8_u8(Opcode::PutOwnBySlot, 0, 0, 1);
        e.emit_u8(Opcode::Ret, 0);
        cases.push(Case {
            name: "vt_put_own_by_slot_new_array",
            bytes: build_1fn(2, 0, e.finish(), vec![]),
            func_id: 0,
            expected_rust_err: Some("inst.object_type"),
            deferred: DeferredGap::None,
        });
    }

    // Pass 7 & Pass 10 CFG joins & pc0 backedge loops (`verify_tests.rs:608-664, 862-926`)
    {
        let mut e = Emitter::new();
        e.emit_u8(Opcode::LoadZero, 0);
        let j = e.emit_jcond1(Opcode::JTrue, 0);
        e.emit_u8_u8(Opcode::NewCell, 0, 0);
        let tgt = e.pos();
        e.patch_i16(j.0, j.1, tgt);
        e.emit_u8(Opcode::Ret, 0);
        cases.push(Case {
            name: "vt_p7_cell_any_join_ret",
            bytes: build_1fn(1, 0, e.finish(), vec![]),
            func_id: 0,
            expected_rust_err: Some("inst.cell_escape"),
            deferred: DeferredGap::None,
        });
    }
    {
        let mut e = Emitter::new();
        e.emit_u8(Opcode::LoadZero, 0);
        e.emit_u8(Opcode::LoadZero, 1);
        let j = e.emit_jcond1(Opcode::JTrue, 0);
        e.emit_u8_u8(Opcode::NewCell, 1, 0);
        let tgt = e.pos();
        e.patch_i16(j.0, j.1, tgt);
        e.emit_u8_u8(Opcode::NewRestArray, 0, 0);
        e.emit_u8(Opcode::Ret, 0);
        cases.push(Case {
            name: "vt_p7_cell_any_join_new_rest_array",
            bytes: build_1fn(2, 0, e.finish(), vec![]),
            func_id: 0,
            expected_rust_err: Some("inst.cell_escape"),
            deferred: DeferredGap::None,
        });
    }
    {
        let mut e = Emitter::new();
        let loop_pc = e.pos();
        e.emit_u8_u8(Opcode::NewCell, 1, 0);
        e.emit_u8_u8(Opcode::LoadCell, 0, 1);
        let j = e.emit_jcond1(Opcode::JTrue, 0);
        e.patch_i16(j.0, j.1, loop_pc);
        e.emit_u8(Opcode::Ret, 0);
        cases.push(Case {
            name: "vt_p10_pc0_backedge_loop_valid",
            bytes: build_1fn(2, 0, e.finish(), vec![]),
            func_id: 0,
            expected_rust_err: None,
            deferred: DeferredGap::None,
        });
    }
    {
        let mut e = Emitter::new();
        let loop_pc = e.pos();
        e.emit_u8_u8(Opcode::Mov, 0, 1);
        e.emit_u8_u8(Opcode::NewCell, 1, 0);
        let j = e.emit_jcond1(Opcode::JTrue, 2);
        e.patch_i16(j.0, j.1, loop_pc);
        e.emit_u8(Opcode::Ret, 0);
        cases.push(Case {
            name: "vt_p10_pc0_backedge_loop_cell_escape",
            bytes: build_1fn(3, 0, e.finish(), vec![]),
            func_id: 0,
            expected_rust_err: Some("inst.cell_escape"),
            deferred: DeferredGap::None,
        });
    }
    // Valid NewClosure + SetClosureUpval inside try block (`verify_tests.rs:254`) on fn 1 (outer)!
    {
        let bytes = build_closure_pair(|em, child| {
            em.emit_u8_i8(Opcode::LoadI8, 0, 1);
            em.emit_u8_u8(Opcode::NewCell, 1, 0);
            em.emit_u8_u16_u8(Opcode::NewClosure, 2, child, 1);
            em.emit_u8_u8_u8(Opcode::SetClosureUpval, 2, 0, 1);
            em.emit_u8(Opcode::Ret, 2);
        });
        cases.push(Case {
            name: "vt_valid_closure_outer_fn",
            bytes: bytes.clone(),
            func_id: 1,
            expected_rust_err: None,
            deferred: DeferredGap::None,
        });
        // Inner fn uses GetUpval + LoadCell -> deferred InterprocUpvalDemands conservative reject!
        cases.push(Case {
            name: "vt_valid_closure_inner_getupval_loadcell",
            bytes,
            func_id: 0,
            expected_rust_err: None,
            deferred: DeferredGap::InterprocUpvalDemands,
        });
    }
    // NewClosure allocates 0 slots for 1-upval target -> Stage 2a catches intraprocedurally!
    {
        let bytes = build_closure_pair(|em, inner| {
            em.emit_u8_u16_u8(Opcode::NewClosure, 0, inner, 0);
            em.emit_u8(Opcode::Ret, 0);
        });
        cases.push(Case {
            name: "vt_new_closure_too_few_upvals",
            bytes,
            func_id: 1,
            expected_rust_err: Some("inst.upval"),
            deferred: DeferredGap::None,
        });
    }

    // =========================================================================
    // C. EXPLICITLY ENUMERATED DEFERRED PHASE 10 (`9.2b`) CASES (ONLY 2 KINDS REMAIN!)
    //    Stage 1 CapManifest, CallBuiltin(405), and SetClosureUpval `nuv` were CLOSED in Step 9.2a!
    // =========================================================================

    // Closed in Step 9.2a: SetClosureUpval slot >= nuv (now `DeferredGap::None`!)
    {
        let bytes = build_closure_pair(|em, inner| {
            em.emit_u8_i8(Opcode::LoadI8, 0, 1);
            em.emit_u8_u8(Opcode::NewCell, 1, 0);
            em.emit_u8_u16_u8(Opcode::NewClosure, 2, inner, 1);
            em.emit_u8_u8_u8(Opcode::SetClosureUpval, 2, 1, 1);
            em.emit_u8(Opcode::Ret, 2);
        });
        cases.push(Case {
            name: "s92a_set_closure_upval_slot_oob",
            bytes,
            func_id: 1,
            expected_rust_err: Some("inst.upval"),
            deferred: DeferredGap::None,
        });
    }
    // Deferred 9.2b-1: Uninitialized closure escapes before cell upval 0 initialized
    {
        let bytes = build_closure_pair(|em, inner| {
            em.emit_u8_u16_u8(Opcode::NewClosure, 0, inner, 1);
            em.emit_u8(Opcode::Ret, 0);
        });
        cases.push(Case {
            name: "deferred_uninit_closure_escapes",
            bytes,
            func_id: 1,
            expected_rust_err: Some("inst.closure_uninit"),
            deferred: DeferredGap::ClosureUninit92b,
        });
    }
    // Deferred 9.2b-2: Inter-procedural UpvalDemands (`outer` passes int into `inner`'s cell upval 0)
    {
        let bytes = build_closure_pair(|em, inner| {
            em.emit_u8_i8(Opcode::LoadI8, 0, 99);
            em.emit_u8_u16_u8(Opcode::NewClosure, 1, inner, 1);
            em.emit_u8_u8_u8(Opcode::SetClosureUpval, 1, 0, 0);
            em.emit_u8(Opcode::Ret, 1);
        });
        cases.push(Case {
            name: "deferred_interproc_non_cell_into_cell_upval",
            bytes,
            func_id: 1,
            expected_rust_err: Some("inst.cell_type"),
            deferred: DeferredGap::InterprocUpvalDemands,
        });
    }
    // Closed in Step 9.2a: CallBuiltin(405) HostCapResolve non-constant operand (now `DeferredGap::None`!)
    {
        let mut mb = ModuleBuilder::new();
        let name = mb.intern_string("dyn_cap");
        let cap = mb.intern_string("exact:http");
        let mut e = Emitter::new();
        e.emit_u8_u32(Opcode::LoadStr, 1, cap);
        e.emit_u8_u16_u8_u8(Opcode::CallBuiltin, 2, 405, 0, 2);
        e.emit_u8(Opcode::Ret, 2);
        let fid = mb.add_function(FuncBuild {
            name_str: name,
            num_regs: 3,
            num_params: 1,
            num_ics: 0,
            num_upvalues: 0,
            flags: 0,
            code: e.finish(),
            handlers: vec![],
        });
        let mut man = CapManifest::default();
        man.add_capability("pkg-a", "exact:http");
        mb.set_cap_manifest(man);
        mb.set_entry(fid as u32);
        cases.push(Case {
            name: "s92a_cap_resolve_405_non_const",
            bytes: mb.finish(),
            func_id: 0,
            expected_rust_err: Some("inst.cap_operand"),
            deferred: DeferredGap::None,
        });
    }
    // Closed in Step 9.2a: Stage 1 CapManifest bad UTF-8 (now `DeferredGap::None`!)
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
        let mut bytes = mb.finish();
        let last = bytes.len() - 1;
        bytes[last] = 0xFF;
        cases.push(Case {
            name: "s92a_stage1_manifest_utf8",
            bytes,
            func_id: 0,
            expected_rust_err: Some("manifest.utf8"),
            deferred: DeferredGap::None,
        });
    }

    // =========================================================================
    // RUN PER-FUNCTION 3-WAY CLASSIFIER AND ENFORCE BOTH HARD GATES
    // =========================================================================
    let mut both_accept = 0usize;
    let mut both_reject = 0usize;
    let mut conservative_deferred = 0usize;
    let mut unchecked_deferred = 0usize;
    let mut unexpected_unchecked: Vec<String> = Vec::new();
    let mut unexpected_conservative: Vec<String> = Vec::new();

    for c in &cases {
        let rust_res = match verify_module_header(&c.bytes) {
            Ok(view) => verify_function(&view, c.func_id),
            Err(e) => Err(e),
        };
        let rust_err_kind = rust_res.as_ref().err().map(|e| e.kind);
        assert_eq!(
            rust_err_kind, c.expected_rust_err,
            "fixture {} changed Rust oracle behavior",
            c.name
        );

        let laser_res = laser_verify::verify_function_full(&c.bytes, c.func_id);
        // Zero traps AND zero resource exhaustion masquerading as semantic rejection!
        if let Err(err) = laser_res {
            match err {
                laser_verify::ibc_cfg::LaserError::Fail(code) => {
                    assert!(
                        code != laser_verify::IBC_ERR_ARENA_OOM
                            && code != laser_verify::IBC_ERR_FUNC_TOO_LARGE
                            && code != laser_verify::IBC_ERR_CFG_FUEL_EXHAUSTED,
                        "resource error Fail({code}) on {}",
                        c.name
                    );
                }
                other => panic!("TRAP on {}: {other:?}", c.name),
            }
        }
        let outcome = match (rust_res.is_ok(), laser_res.is_ok()) {
            (true, true) => DiffOutcome::BothAccept,
            (false, false) => DiffOutcome::BothReject,
            (true, false) => DiffOutcome::LaserConservativeReject,
            (false, true) => DiffOutcome::LaserUncheckedAccept,
        };

        match outcome {
            DiffOutcome::BothAccept => {
                both_accept += 1;
                assert_eq!(
                    c.deferred,
                    DeferredGap::None,
                    "fixture {} marked deferred {:?} but agreed on accept",
                    c.name,
                    c.deferred
                );
            }
            DiffOutcome::BothReject => {
                both_reject += 1;
                assert_eq!(
                    c.deferred,
                    DeferredGap::None,
                    "fixture {} marked deferred {:?} but agreed on reject",
                    c.name,
                    c.deferred
                );
            }
            DiffOutcome::LaserConservativeReject => {
                if c.deferred == DeferredGap::None {
                    unexpected_conservative.push(format!(
                        "{} (func {}): Rust Ok, Laser Err({:?})",
                        c.name,
                        c.func_id,
                        laser_res.unwrap_err()
                    ));
                } else {
                    conservative_deferred += 1;
                }
            }
            DiffOutcome::LaserUncheckedAccept => {
                let kind = rust_err_kind.unwrap_or("unknown");
                if c.deferred == DeferredGap::None {
                    unexpected_unchecked.push(format!(
                        "{} (func {}): Rust Err({kind}), Laser Ok",
                        c.name, c.func_id
                    ));
                } else {
                    // Verify deferred kind matches ONLY the 2 remaining Phase 10 (9.2b) kinds!
                    let allowed = match c.deferred {
                        DeferredGap::ClosureUninit92b => kind == "inst.closure_uninit",
                        DeferredGap::InterprocUpvalDemands => {
                            matches!(kind, "inst.cell_type" | "inst.upval_type" | "inst.cell_escape")
                        }
                        DeferredGap::None => false,
                    };
                    assert!(
                        allowed,
                        "fixture {} had Rust kind {kind} incompatible with deferred tag {:?}",
                        c.name, c.deferred
                    );
                    unchecked_deferred += 1;
                }
            }
        }
    }

    assert!(
        unexpected_unchecked.is_empty(),
        "HARD GATE 1 FAILED — unexplained LaserUncheckedAccept(s):\n{}",
        unexpected_unchecked.join("\n")
    );
    assert!(
        unexpected_conservative.is_empty(),
        "HARD GATE 2 FAILED — unexplained LaserConservativeReject(s):\n{}",
        unexpected_conservative.join("\n")
    );
    assert!(both_accept >= 10, "expected >= 10 BothAccept fixtures, got {both_accept}");
    assert!(both_reject >= 30, "expected >= 30 BothReject fixtures, got {both_reject}");
    eprintln!(
        "[Step 8.2 3-way differential] total={} | BothAccept={} | BothReject={} | DeferredConservative={} | DeferredUnchecked={} | UnexplainedUnchecked=0 | UnexplainedConservative=0",
        cases.len(),
        both_accept,
        both_reject,
        conservative_deferred,
        unchecked_deferred,
    );
}
