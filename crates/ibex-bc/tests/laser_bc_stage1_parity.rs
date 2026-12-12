#![cfg(all(feature = "laser-bc-stage1", not(miri)))]
//! Phase 10 Step 10.2 (`LLP 0025.000`): Exhaustive Stage 1 first-error `VerifyError.kind` parity,
//! `IbcHeader` field-by-field equality, multi-fault precedence, 10,000-case structure-aware
//! differential fuzzing, and paired Stage 1 / end-to-end benchmarks comparing
//! `verify_module_header_laser` against the independent `verify_module_header_rust` oracle.

use ibex_bc::format::{
    Emitter, ExceptionHandler, FuncBuild, IBC_FLAG_DEBUG_FUNC_FILE, IBC_FLAG_FUNC_PACKAGES,
    LineEntry, LiteralConst, ModuleBuilder,
};
use ibex_bc::manifest::{CapManifest, IBC_FLAG_CAP_MANIFEST, PROFILE_WEB_CORE};
use ibex_bc::opcode::Opcode;
use ibex_bc::verify::{
    verify_function, verify_module_header, verify_module_header_laser, verify_module_header_rust,
};

fn build_rich_valid_module() -> Vec<u8> {
    let mut mb = ModuleBuilder::new();
    let s_main = mb.intern_string("main");
    let s_helper = mb.intern_string("helper");
    let s_k1 = mb.intern_string("alpha");
    let s_k2 = mb.intern_string("beta");
    let s_val = mb.intern_string("hello_utf8_café_東京");
    let s_pkg = mb.intern_string("pkg.demo");
    let _c0 = mb.add_const_f64(42.5);
    let _c1 = mb.add_const_f64(-123.0);

    let _ot = mb.add_obj_template(vec![
        (s_k1, LiteralConst::F64(1.0)),
        (s_k2, LiteralConst::Str(s_val)),
    ]);
    let _at = mb.add_arr_template(vec![
        LiteralConst::Undefined,
        LiteralConst::Undefined,
        LiteralConst::Null,
        LiteralConst::Bool(true),
        LiteralConst::F64(7.0),
        LiteralConst::Str(s_k1),
    ]);

    let mut e0 = Emitter::new();
    e0.emit_u8_i8(Opcode::LoadI8, 0, 1);
    e0.emit_u8_i8(Opcode::LoadI8, 1, 2);
    e0.emit_u8_u8_u8(Opcode::AddN, 0, 0, 1);
    e0.emit_u8(Opcode::Ret, 0);
    let f0 = mb.add_function(FuncBuild {
        name_str: s_main,
        num_regs: 3,
        num_params: 0,
        num_ics: 1,
        num_upvalues: 0,
        flags: 0,
        code: e0.finish(),
        handlers: vec![ExceptionHandler {
            try_start: 0,
            try_end: 3,
            handler_pc: 3,
            exc_reg: 1,
            pad: 0,
        }],
    });
    mb.set_func_package_str(f0, s_pkg);

    let f1 = mb.add_function(FuncBuild {
        name_str: s_helper,
        num_regs: 1,
        num_params: 0,
        num_ics: 0,
        num_upvalues: 0,
        flags: 0,
        code: vec![Opcode::RetUndef as u8],
        handlers: vec![],
    });
    mb.set_source_file("app.ts");
    mb.set_func_source_file(f1, "lib.ts");
    mb.set_func_line_table(
        f0,
        vec![
            LineEntry { pc: 0, line: 1, col: 1 },
            LineEntry { pc: 3, line: 2, col: 3 },
        ],
    );

    let mut cap = CapManifest::default();
    cap.require_profile(PROFILE_WEB_CORE);
    cap.add_capability("pkg.demo", "net:https://api.example.com");
    cap.add_capability("pkg.utf8.café", "kv:東京/🚆");
    mb.set_cap_manifest(cap);
    mb.set_entry(f0 as u32);
    mb.finish()
}

fn build_small_valid_module() -> Vec<u8> {
    let mut mb = ModuleBuilder::new();
    let s = mb.intern_string("main");
    let f0 = mb.add_function(FuncBuild {
        name_str: s,
        num_regs: 1,
        num_params: 0,
        num_ics: 0,
        num_upvalues: 0,
        flags: 0,
        code: vec![Opcode::RetUndef as u8],
        handlers: vec![],
    });
    mb.set_entry(f0 as u32);
    mb.finish()
}

fn assert_exact_stage1_parity(bytes: &[u8], ctx: &str) {
    let r = verify_module_header_rust(bytes);
    let l = verify_module_header_laser(bytes);
    let active = verify_module_header(bytes);
    match (&r, &l) {
        (Ok(rv), Ok(lv)) => {
            assert_eq!(rv.header, lv.header, "header mismatch on {ctx}");
            assert_eq!(rv.bytes.len(), lv.bytes.len(), "slice len mismatch on {ctx}");
        }
        (Err(re), Err(le)) => {
            assert_eq!(
                re.kind, le.kind,
                "first-error kind mismatch on {ctx}: rust={re:?}, laser={le:?}"
            );
        }
        _ => panic!(
            "accept/reject divergence on {ctx}: rust={:?}, laser={:?}",
            r.err(),
            l.err()
        ),
    }
    // Active entry point `verify_module_header` must match both!
    match (&r, &active) {
        (Ok(rv), Ok(av)) => assert_eq!(rv.header, av.header, "active header mismatch on {ctx}"),
        (Err(re), Err(ae)) => assert_eq!(re.kind, ae.kind, "active kind mismatch on {ctx}"),
        _ => panic!(
            "active divergence on {ctx}: rust={:?}, active={:?}",
            r.err(),
            active.err()
        ),
    }
}

fn assert_expected_kind(bytes: &[u8], expected_kind: &str, ctx: &str) {
    let r = verify_module_header_rust(bytes)
        .err()
        .unwrap_or_else(|| panic!("{ctx}: rust unexpectedly accepted"));
    let l = verify_module_header_laser(bytes)
        .err()
        .unwrap_or_else(|| panic!("{ctx}: laser unexpectedly accepted"));
    assert_eq!(r.kind, expected_kind, "{ctx}: rust kind mismatch (got {r:?})");
    assert_eq!(l.kind, expected_kind, "{ctx}: laser kind mismatch (got {l:?})");
}

#[test]
fn step_102_exhaustive_stage1_first_error_kind_and_precedence_parity() {
    assert!(ibex_bc::laser_bc_stage1_active());
    let base = build_rich_valid_module();
    assert_exact_stage1_parity(&base, "rich_valid");
    assert_exact_stage1_parity(&build_small_valid_module(), "small_valid");

    // 1. header.truncated
    assert_expected_kind(&base[..0], "header.truncated", "empty");
    assert_expected_kind(&base[..67], "header.truncated", "len67");

    // 2. header.magic
    let mut b = base.clone();
    b[0] = b'X';
    assert_expected_kind(&b, "header.magic", "bad_magic");

    // 3. header.version
    let mut b = base.clone();
    b[4..6].copy_from_slice(&99u16.to_le_bytes());
    assert_expected_kind(&b, "header.version", "bad_version");

    // 4. header.flags
    let mut b = base.clone();
    b[6..8].copy_from_slice(&0x0080u16.to_le_bytes());
    assert_expected_kind(&b, "header.flags", "unknown_flags");

    // 5. header.entry (num_functions == 0 and entry_func >= num_functions)
    let mut b = base.clone();
    b[8..12].copy_from_slice(&0u32.to_le_bytes());
    assert_expected_kind(&b, "header.entry", "zero_funcs");
    let mut b = base.clone();
    b[12..16].copy_from_slice(&2u32.to_le_bytes());
    assert_expected_kind(&b, "header.entry", "entry_oob");

    // 6. header.pool_limit (consts, obj_tmpls, arr_tmpls > 65536)
    for off in [28usize, 36, 44] {
        let mut b = base.clone();
        b[off..off + 4].copy_from_slice(&65537u32.to_le_bytes());
        assert_expected_kind(&b, "header.pool_limit", &format!("pool_limit_off_{off}"));
    }

    // 7. header.bounds (consts/code/strings/exc/funcs overflow or OOB on 64-bit -> "header.bounds")
    let mut b = base.clone();
    b[24..28].copy_from_slice(&0xFFFF_FFF0u32.to_le_bytes());
    assert_expected_kind(&b, "header.bounds", "consts_oob");
    let mut b = base.clone();
    b[56..60].copy_from_slice(&0xFFFF_FFFFu32.to_le_bytes());
    assert_expected_kind(&b, "header.bounds", "code_len_oob");
    // Huge `num_strings` triggering `count > U32_MAX / stride` in Laser's u32 check:
    // on 64-bit, Rust usize does NOT overflow and returns `header.bounds`; Laser must match!
    let mut b = base.clone();
    b[20..24].copy_from_slice(&0x5000_0000u32.to_le_bytes());
    let expected_huge_kind = if cfg!(target_pointer_width = "64") {
        "header.bounds"
    } else {
        "header.overflow"
    };
    assert_expected_kind(&b, expected_huge_kind, "huge_num_strings_u32_mul_wrap");

    // 8. strings.entry & strings.utf16_align
    let strings_off = u32::from_le_bytes(base[16..20].try_into().unwrap()) as usize;
    let mut b = base.clone();
    // Corrupt string #0 small entry len=254, off=0x7FFFFF -> exceeds data_len
    let bad_entry = (254u32 << 24) | (0x007F_FFFFu32 << 1);
    b[strings_off + 8..strings_off + 12].copy_from_slice(&bad_entry.to_le_bytes());
    assert_expected_kind(&b, "strings.entry", "strings_entry_oob");
    let mut b = base.clone();
    // Corrupt string #0 to is_two_byte=1 with odd len=3, rel_off=0 -> strings.utf16_align
    let bad_u16 = (3u32 << 24) | 1u32;
    b[strings_off + 8..strings_off + 12].copy_from_slice(&bad_u16.to_le_bytes());
    assert_expected_kind(&b, "strings.utf16_align", "strings_utf16_odd");

    // 9. exc.*: exc.func_id, exc.order, exc.decode, exc.count, exc.reg, exc.total
    let exc_off = u32::from_le_bytes(base[60..64].try_into().unwrap()) as usize;
    let mut b = base.clone();
    b[exc_off + 8..exc_off + 12].copy_from_slice(&99u32.to_le_bytes());
    assert_expected_kind(&b, "exc.func_id", "exc_func_id");
    let mut b = base.clone();
    b[64..68].copy_from_slice(&99u32.to_le_bytes()); // num_exc mismatch
    assert_expected_kind(&b, "exc.total", "exc_total");
    let mut b = base.clone();
    // Set rel offset inside exc entry past stream_len -> exc.decode
    b[exc_off + 12..exc_off + 16].copy_from_slice(&9999u32.to_le_bytes());
    assert_expected_kind(&b, "exc.decode", "exc_decode_rel");

    // Build a 2-handler-func module to test exc.order, exc.count, exc.reg
    {
        let mut mb = ModuleBuilder::new();
        let sn = mb.intern_string("f");
        for _ in 0..2 {
            mb.add_function(FuncBuild {
                name_str: sn,
                num_regs: 2,
                num_params: 0,
                num_ics: 0,
                num_upvalues: 0,
                flags: 0,
                code: vec![Opcode::RetUndef as u8],
                handlers: vec![ExceptionHandler {
                    try_start: 0,
                    try_end: 1,
                    handler_pc: 0,
                    exc_reg: 0,
                    pad: 0,
                }],
            });
        }
        let m2 = mb.finish();
        let eo = u32::from_le_bytes(m2[60..64].try_into().unwrap()) as usize;
        let mut bad = m2.clone();
        // Set second exc dir entry func_id = 0 (not strictly ascending!)
        bad[eo + 16..eo + 20].copy_from_slice(&0u32.to_le_bytes());
        assert_expected_kind(&bad, "exc.order", "exc_order");
    }

    // 10. funcs.overflow_idx
    let funcs_off = u32::from_le_bytes(base[48..52].try_into().unwrap()) as usize;
    let mut b = base.clone();
    let bad_ov = (1u32 << 31) | 7u32;
    b[funcs_off..funcs_off + 4].copy_from_slice(&bad_ov.to_le_bytes());
    assert_expected_kind(&b, "funcs.overflow_idx", "funcs_ov_idx");

    // 11. debug.flags, debug.truncated, debug.bounds, debug.source_file, debug.func_source_file
    let mut b = base.clone();
    b[6..8].copy_from_slice(&IBC_FLAG_DEBUG_FUNC_FILE.to_le_bytes());
    assert_expected_kind(&b, "debug.flags", "debug_flags");

    // Find debug_off (= funcs_end) on a debug-only module without cap manifest
    let debug_mod = {
        let mut mb = ModuleBuilder::new();
        let sn = mb.intern_string("main");
        let f0 = mb.add_function(FuncBuild {
            name_str: sn,
            num_regs: 1,
            num_params: 0,
            num_ics: 0,
            num_upvalues: 0,
            flags: 0,
            code: vec![Opcode::RetUndef as u8],
            handlers: vec![],
        });
        mb.set_source_file("a.ts");
        mb.set_func_source_file(f0, "b.ts");
        mb.set_func_line_table(f0, vec![LineEntry { pc: 0, line: 3, col: 1 }]);
        mb.finish()
    };
    assert_exact_stage1_parity(&debug_mod, "debug_mod_valid");
    let fo = u32::from_le_bytes(debug_mod[48..52].try_into().unwrap()) as usize;
    // 1 small func (12B) + ov_count(4B, = 0) = debug_off at fo + 16
    let dbg_off = fo + 16;
    assert_expected_kind(&debug_mod[..dbg_off + 4], "debug.truncated", "debug_truncated");
    assert_expected_kind(&debug_mod[..debug_mod.len() - 1], "debug.bounds", "debug_bounds_trunc");
    let mut b = debug_mod.clone();
    b[dbg_off..dbg_off + 4].copy_from_slice(&999u32.to_le_bytes());
    assert_expected_kind(&b, "debug.source_file", "debug_src_file");
    // Corrupt per-function source file entry (> num_strings)
    let mut b = debug_mod.clone();
    // After 8B dbg hdr + (1+1)*2B = 4B line offs -> func_files at dbg_off + 12
    b[dbg_off + 12..dbg_off + 16].copy_from_slice(&999u32.to_le_bytes());
    assert_expected_kind(&b, "debug.func_source_file", "debug_func_src_file");

    // 12. manifest.truncated, manifest.profile, manifest.bounds, manifest.utf8
    let cap_mod = {
        let mut mb = ModuleBuilder::new();
        let sn = mb.intern_string("main");
        mb.add_function(FuncBuild {
            name_str: sn,
            num_regs: 1,
            num_params: 0,
            num_ics: 0,
            num_upvalues: 0,
            flags: 0,
            code: vec![Opcode::RetUndef as u8],
            handlers: vec![],
        });
        let mut cap = CapManifest::default();
        cap.require_profile(PROFILE_WEB_CORE);
        cap.add_capability("pkg", "cap");
        mb.set_cap_manifest(cap);
        mb.finish()
    };
    assert_exact_stage1_parity(&cap_mod, "cap_mod_valid");
    let cfo = u32::from_le_bytes(cap_mod[48..52].try_into().unwrap()) as usize;
    let man_off = cfo + 16;
    assert_expected_kind(&cap_mod[..man_off + 4], "manifest.truncated", "manifest_truncated_hdr");
    assert_expected_kind(&cap_mod[..cap_mod.len() - 1], "manifest.bounds", "manifest_bounds_entry");
    let mut b = cap_mod.clone();
    b[man_off..man_off + 4].copy_from_slice(&0x8000_0000u32.to_le_bytes());
    assert_expected_kind(&b, "manifest.profile", "manifest_bad_profile");
    let mut b = cap_mod.clone();
    // Corrupt "pkg" byte at man_off + 12 to invalid UTF-8 0xFF
    b[man_off + 12] = 0xFF;
    assert_expected_kind(&b, "manifest.utf8", "manifest_bad_utf8");

    // 13. obj_tmpls.entry, obj_tmpls.key, obj_tmpls.str
    let obj_off = u32::from_le_bytes(base[32..36].try_into().unwrap()) as usize;
    let mut b = base.clone();
    b[obj_off + 8..obj_off + 12].copy_from_slice(&0x0FFF_FFFFu32.to_le_bytes());
    assert_expected_kind(&b, "obj_tmpls.entry", "obj_tmpls_entry_oob");
    // Build a minimal obj_tmpl module to cleanly poke key id vs literal str id
    {
        let mut mb = ModuleBuilder::new();
        let s0 = mb.intern_string("m");
        let s1 = mb.intern_string("k");
        let _ot = mb.add_obj_template(vec![(s1, LiteralConst::Str(s0))]);
        mb.add_function(FuncBuild {
            name_str: s0,
            num_regs: 1,
            num_params: 0,
            num_ics: 0,
            num_upvalues: 0,
            flags: 0,
            code: vec![Opcode::RetUndef as u8],
            handlers: vec![],
        });
        let om = mb.finish();
        assert_exact_stage1_parity(&om, "obj_min_valid");
        let oo = u32::from_le_bytes(om[32..36].try_into().unwrap()) as usize;
        // Layout: 12B hdr + 2B ks_dir + 2B val_dir = 16B; ks_blob: [count=1, key=1]; val_blob: [ks_id=0, tag=10, sid=0]
        let mut bad_key = om.clone();
        bad_key[oo + 17] = 99; // key sid=99 >= num_strings
        assert_expected_kind(&bad_key, "obj_tmpls.key", "obj_tmpls_bad_key");
        let mut bad_str = om.clone();
        bad_str[oo + 20] = 99; // val str sid=99 >= num_strings
        assert_expected_kind(&bad_str, "obj_tmpls.str", "obj_tmpls_bad_str");
    }

    // 14. arr_tmpls.entry, arr_tmpls.str
    {
        let mut mb = ModuleBuilder::new();
        let s0 = mb.intern_string("m");
        let _at = mb.add_arr_template(vec![LiteralConst::Str(s0)]);
        mb.add_function(FuncBuild {
            name_str: s0,
            num_regs: 1,
            num_params: 0,
            num_ics: 0,
            num_upvalues: 0,
            flags: 0,
            code: vec![Opcode::RetUndef as u8],
            handlers: vec![],
        });
        let am = mb.finish();
        assert_exact_stage1_parity(&am, "arr_min_valid");
        let ao = u32::from_le_bytes(am[40..44].try_into().unwrap()) as usize;
        let mut bad_entry = am.clone();
        bad_entry[ao..ao + 4].copy_from_slice(&0x0FFF_FFFFu32.to_le_bytes());
        assert_expected_kind(&bad_entry, "arr_tmpls.entry", "arr_tmpls_bad_entry");
        // Layout: 4B ahdr + 2B dir + [count=1, tag=10, sid=0] -> sid at ao + 8
        let mut bad_str = am.clone();
        bad_str[ao + 8] = 99;
        assert_expected_kind(&bad_str, "arr_tmpls.str", "arr_tmpls_bad_str");
    }

    // 15. Multi-fault precedence: bad magic + bad version + bad flags -> MUST report header.magic first;
    //     bad debug.flags + bad obj_tmpls -> MUST report debug.flags first!
    let mut mf = base.clone();
    mf[0] = b'Z';
    mf[4..6].copy_from_slice(&99u16.to_le_bytes());
    mf[6..8].copy_from_slice(&0xFFFFu16.to_le_bytes());
    assert_expected_kind(&mf, "header.magic", "multi_fault_magic_first");

    let mut mf2 = base.clone();
    mf2[6..8].copy_from_slice(&(IBC_FLAG_DEBUG_FUNC_FILE | IBC_FLAG_CAP_MANIFEST | IBC_FLAG_FUNC_PACKAGES).to_le_bytes());
    mf2[obj_off + 8..obj_off + 12].copy_from_slice(&0x0FFF_FFFFu32.to_le_bytes());
    assert_expected_kind(&mf2, "debug.flags", "multi_fault_debug_flags_before_obj_tmpls");

    // 16. Boundary check: num_obj_tmpls == 65536 (valid u16 index range 0..=65535; both oracles agree!)
    let mut b65536 = base.clone();
    b65536[36..40].copy_from_slice(&65536u32.to_le_bytes());
    assert_exact_stage1_parity(&b65536, "num_obj_tmpls_65536_boundary");
}

#[test]
fn step_102_differential_fuzz_10000_structure_aware_mutations_zero_divergences() {
    let seeds = [
        build_small_valid_module(),
        build_rich_valid_module(),
    ];
    let mut state: u64 = 0x102A_5EED_CAFE_BABEu64;
    let mut next = || -> u64 {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        state
    };

    let mut accepted = 0usize;
    let mut rejected = 0usize;
    for case in 0..10_000usize {
        let mut buf = seeds[case % seeds.len()].clone();
        match case % 10 {
            0 => {
                // Prefix truncation
                let len = (next() as usize) % (buf.len() + 1);
                buf.truncate(len);
            }
            1 => {
                // Single-byte flip anywhere
                let idx = (next() as usize) % buf.len();
                buf[idx] ^= 1u8 << ((next() % 8) as u8);
            }
            2 => {
                // Header field corruption (u16 flags/version or u32 off/count)
                let off = [4, 6, 8, 12, 16, 20, 24, 28, 32, 36, 40, 44, 48, 52, 56, 60, 64][(next() as usize) % 17];
                if off + 4 <= buf.len() && off >= 8 {
                    let v = match next() % 5 {
                        0 => 0u32,
                        1 => 1u32,
                        2 => 65536u32,
                        3 => 65537u32,
                        _ => (next() as u32) | 0x8000_0000,
                    };
                    buf[off..off + 4].copy_from_slice(&v.to_le_bytes());
                } else {
                    let v = (next() as u16) & 0x1F;
                    buf[off..off + 2].copy_from_slice(&v.to_le_bytes());
                }
            }
            3 => {
                // Multi-byte random overwrite inside section bodies
                let pos = 68 + ((next() as usize) % buf.len().saturating_sub(68).max(1));
                let n = 1 + ((next() as usize) % 6);
                for k in 0..n {
                    if pos + k < buf.len() {
                        buf[pos + k] = next() as u8;
                    }
                }
            }
            4 => {
                // Corrupt trailing CapManifest / UTF-8 region
                let start = buf.len().saturating_sub(48);
                let pos = start + ((next() as usize) % (buf.len() - start).max(1));
                buf[pos] = [0x80, 0xC0, 0xED, 0xA0, 0xF4, 0xFF, 0x00][(next() as usize) % 7];
            }
            5 => {
                // Combine two faults simultaneously to stress first-error precedence
                let i1 = (next() as usize) % buf.len();
                let i2 = (next() as usize) % buf.len();
                buf[i1] ^= (next() as u8) | 1;
                buf[i2] = buf[i2].wrapping_add(1);
            }
            6 => {
                // Append trailing garbage (must stay accepted if valid!)
                let extra = 1 + ((next() as usize) % 16);
                for _ in 0..extra {
                    buf.push(next() as u8);
                }
            }
            7 => {
                // Toggle flag bits only
                let f = (next() as u16) & 0x001F;
                buf[6..8].copy_from_slice(&f.to_le_bytes());
            }
            8 => {
                // Zero out random 4-byte word in body
                if buf.len() > 72 {
                    let pos = 68 + ((next() as usize) % (buf.len() - 72));
                    buf[pos..pos + 4].copy_from_slice(&[0; 4]);
                }
            }
            _ => {
                // Pure random bytes (0..128B)
                let len = (next() as usize) % 128;
                buf = (0..len).map(|_| next() as u8).collect();
            }
        }
        let r = verify_module_header_rust(&buf);
        let l = verify_module_header_laser(&buf);
        match (&r, &l) {
            (Ok(rv), Ok(lv)) => {
                accepted += 1;
                assert_eq!(rv.header, lv.header, "fuzz case {case}: header mismatch");
            }
            (Err(re), Err(le)) => {
                rejected += 1;
                assert_eq!(
                    re.kind, le.kind,
                    "fuzz case {case}: first-error kind mismatch rust={re:?} laser={le:?}"
                );
            }
            _ => panic!(
                "fuzz case {case}: accept/reject mismatch rust={:?} laser={:?}",
                r.err(),
                l.err()
            ),
        }
    }
    assert!(accepted > 100 && rejected > 5000, "non-vacuous coverage check: acc={accepted} rej={rejected}");
}

#[test]
#[ignore = "manual release benchmark for LLP 0025.000 Step 10.2 Stage 1 graduation gate"]
fn bench_step_102_stage1_laser_vs_rust() {
    use std::hint::black_box;
    use std::time::Instant;

    // 1. Small module (no debug, no manifest)
    let small = build_small_valid_module();
    // 2. Medium module (20 funcs + debug + strings + consts)
    let medium = {
        let mut mb = ModuleBuilder::new();
        for i in 0..20u32 {
            let sn = mb.intern_string(&format!("fn_{i}_handler"));
            let _ = mb.add_const_f64(i as f64 * 1.5);
            let mut e = Emitter::new();
            e.emit_u8_i8(Opcode::LoadI8, 0, i as i8);
            e.emit_u8(Opcode::Ret, 0);
            let fid = mb.add_function(FuncBuild {
                name_str: sn,
                num_regs: 2,
                num_params: 0,
                num_ics: 0,
                num_upvalues: 0,
                flags: 0,
                code: e.finish(),
                handlers: vec![],
            });
            mb.set_func_line_table(fid, vec![LineEntry { pc: 0, line: i + 1, col: 1 }]);
        }
        mb.set_source_file("bundle.ts");
        mb.finish()
    };
    // 3. Template-heavy module (64 obj + 64 arr templates)
    let tmpl_heavy = {
        let mut mb = ModuleBuilder::new();
        let sn = mb.intern_string("main");
        let keys: Vec<u32> = (0..16).map(|i| mb.intern_string(&format!("prop_{i}"))).collect();
        for i in 0..64usize {
            let pairs = (0..4)
                .map(|j| (keys[(i + j) % keys.len()], LiteralConst::F64((i + j) as f64)))
                .collect();
            let _ = mb.add_obj_template(pairs);
            let elems = (0..6)
                .map(|j| LiteralConst::Str(keys[(i + j) % keys.len()]))
                .collect();
            let _ = mb.add_arr_template(elems);
        }
        mb.add_function(FuncBuild {
            name_str: sn,
            num_regs: 1,
            num_params: 0,
            num_ics: 0,
            num_upvalues: 0,
            flags: 0,
            code: vec![Opcode::RetUndef as u8],
            handlers: vec![],
        });
        mb.finish()
    };
    // 4. CapManifest with 64 short-string entries (4-12B strings, tests per-call overhead!)
    let cap_64_short = {
        let mut mb = ModuleBuilder::new();
        let sn = mb.intern_string("main");
        mb.add_function(FuncBuild {
            name_str: sn,
            num_regs: 1,
            num_params: 0,
            num_ics: 0,
            num_upvalues: 0,
            flags: 0,
            code: vec![Opcode::RetUndef as u8],
            handlers: vec![],
        });
        let mut cap = CapManifest::default();
        cap.require_profile(PROFILE_WEB_CORE);
        for i in 0..64u32 {
            cap.add_capability(format!("pkg{i:02}"), format!("fs:r{i:02}"));
        }
        mb.set_cap_manifest(cap);
        mb.finish()
    };
    // 5. CapManifest with large-string UTF-8 entries (512B ASCII + UTF-8 mix)
    let cap_large_str = {
        let mut mb = ModuleBuilder::new();
        let sn = mb.intern_string("main");
        mb.add_function(FuncBuild {
            name_str: sn,
            num_regs: 1,
            num_params: 0,
            num_ics: 0,
            num_upvalues: 0,
            flags: 0,
            code: vec![Opcode::RetUndef as u8],
            handlers: vec![],
        });
        let mut cap = CapManifest::default();
        cap.require_profile(PROFILE_WEB_CORE);
        let long_pkg = "org.example.service.module.".repeat(18);
        let long_cap = "net:https://api.example.com/v2/café/東京/resource/".repeat(10);
        for i in 0..4u32 {
            cap.add_capability(format!("{long_pkg}{i}"), format!("{long_cap}{i}"));
        }
        mb.set_cap_manifest(cap);
        mb.finish()
    };

    let fixtures: [(&str, &[u8], usize); 5] = [
        ("small_1fn", &small, 400_000),
        ("medium_20fn_dbg", &medium, 80_000),
        ("tmpl_heavy_64x2", &tmpl_heavy, 15_000),
        ("cap_64_short_str", &cap_64_short, 40_000),
        ("cap_large_utf8_str", &cap_large_str, 40_000),
    ];

    println!("=== Stage 1 Paired Benchmark (verify_module_header_laser vs verify_module_header_rust, 5 rounds) ===");
    for (name, bytes, iters) in fixtures {
        // Warmup
        for _ in 0..(iters / 10).max(50) {
            black_box(verify_module_header_rust(black_box(bytes)).unwrap());
            black_box(verify_module_header_laser(black_box(bytes)).unwrap());
        }
        let mut r_ns = Vec::with_capacity(5);
        let mut l_ns = Vec::with_capacity(5);
        for round in 0..5 {
            if round % 2 == 0 {
                let t0 = Instant::now();
                for _ in 0..iters {
                    black_box(verify_module_header_rust(black_box(bytes)).unwrap());
                }
                r_ns.push(t0.elapsed().as_nanos() as f64 / iters as f64);
                let t1 = Instant::now();
                for _ in 0..iters {
                    black_box(verify_module_header_laser(black_box(bytes)).unwrap());
                }
                l_ns.push(t1.elapsed().as_nanos() as f64 / iters as f64);
            } else {
                let t1 = Instant::now();
                for _ in 0..iters {
                    black_box(verify_module_header_laser(black_box(bytes)).unwrap());
                }
                l_ns.push(t1.elapsed().as_nanos() as f64 / iters as f64);
                let t0 = Instant::now();
                for _ in 0..iters {
                    black_box(verify_module_header_rust(black_box(bytes)).unwrap());
                }
                r_ns.push(t0.elapsed().as_nanos() as f64 / iters as f64);
            }
        }
        r_ns.sort_by(|a, b| a.total_cmp(b));
        l_ns.sort_by(|a, b| a.total_cmp(b));
        let rm = r_ns[2];
        let lm = l_ns[2];
        println!(
            "Stage1 | {name:20} | Rust={rm:8.1} ns | Laser={lm:8.1} ns | ratio={:.3}x",
            lm / rm
        );
    }

    // End-to-end (Stage 1 + Stage 2 verify_function) on medium_20fn_dbg
    let e2e_iters = 10_000usize;
    let mut r_e2e = Vec::with_capacity(5);
    let mut l_e2e = Vec::with_capacity(5);
    for _ in 0..5 {
        let t0 = Instant::now();
        for _ in 0..e2e_iters {
            let v = verify_module_header_rust(black_box(&medium)).unwrap();
            for fid in 0..v.header.num_functions {
                verify_function(&v, fid).unwrap();
            }
        }
        r_e2e.push(t0.elapsed().as_nanos() as f64 / e2e_iters as f64);
        let t1 = Instant::now();
        for _ in 0..e2e_iters {
            let v = verify_module_header_laser(black_box(&medium)).unwrap();
            for fid in 0..v.header.num_functions {
                verify_function(&v, fid).unwrap();
            }
        }
        l_e2e.push(t1.elapsed().as_nanos() as f64 / e2e_iters as f64);
    }
    r_e2e.sort_by(|a, b| a.total_cmp(b));
    l_e2e.sort_by(|a, b| a.total_cmp(b));
    println!(
        "E2E    | medium_20fn_s1+s2    | Rust={:8.1} ns | Laser={:8.1} ns | ratio={:.3}x",
        r_e2e[2],
        l_e2e[2],
        l_e2e[2] / r_e2e[2]
    );
}
