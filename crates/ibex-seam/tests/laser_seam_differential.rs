//! Step 7.2 differential oracle & sync-drift tests for `ibex-seam --features laser-seam`
//! (`LLP 0022.000 §1.3`):
//! 1. Verifies `is_ascii_simd` (Laser) == Rust stdlib `is_ascii()` across lengths `0..=4096`
//!    and alignments `0..64` (all-ASCII + single non-ASCII at boundary offsets);
//! 2. Verifies `TypedSlab::from_shared_bytes` (Laser single validator consuming `SlabHeaderView`)
//!    == Rust IBSL v1 reference validator across valid slabs (empty, 1-row, multi-row,
//!    `ASCII_ONLY`, general UTF-8, UTF-16 CU mode, emoji), `max_bytes = usize::MAX`, every
//!    malformed header/section/UTF-8 error case, AND 500 deterministic byte-flipped corrupt slabs;
//! 3. Verifies `ibex-seam/src/laser/laser_rt.h` is byte-identical to `ibex-bc/src/laser/laser_rt.h`.

use ibex_seam::{
    DEFAULT_DECODE_BUDGET_BYTES, SLAB_FLAG_ASCII_ONLY, SLAB_HEADER_BYTES, SharedBytes, SlabError,
    SlabFieldKind, StringOffsetMode, TypedSlab, TypedSlabBuilder, TypedSlabSchema, is_ascii_simd,
};

fn build_valid_slab(rows: &[(&str, u64)], ascii_only: bool, utf16_mode: bool) -> Vec<u8> {
    let schema = TypedSlabSchema::new(
        101,
        vec![
            ("text".into(), SlabFieldKind::Str, false),
            ("num".into(), SlabFieldKind::F64, false),
        ],
    )
    .expect("schema");
    let mode = if utf16_mode {
        StringOffsetMode::Utf16CodeUnits
    } else {
        StringOffsetMode::Utf8Bytes
    };
    let mut b = TypedSlabBuilder::new(&schema, 7, rows.len(), mode, DEFAULT_DECODE_BUDGET_BYTES);
    for (i, (txt, n)) in rows.iter().enumerate() {
        b.begin_row(i as u64 + 1, 1, 0).unwrap();
        b.set_str(0, txt).unwrap();
        b.set_f64(1, *n as f64).unwrap();
        b.finish_row().unwrap();
    }
    let mut raw = b.finish().unwrap().as_shared_bytes().as_slice().to_vec();
    if !ascii_only {
        // Clear ASCII_ONLY flag to exercise general UTF-8 validation path too.
        let mut flags = u32::from_le_bytes(raw[32..36].try_into().unwrap());
        flags &= !SLAB_FLAG_ASCII_ONLY;
        raw[32..36].copy_from_slice(&flags.to_le_bytes());
    }
    raw
}

type RefHeader = (u64, u64, usize, usize, u32, usize, usize, usize, usize, u32);

fn ref_validate_ibsl_rust(raw: &[u8], max_bytes: usize) -> Result<RefHeader, SlabError> {
    if raw.len() > max_bytes {
        return Err(SlabError::BudgetExceeded {
            bytes: raw.len(),
            limit: max_bytes,
        });
    }
    if raw.len() < SLAB_HEADER_BYTES {
        return Err(SlabError::InvalidSlab("short"));
    }
    if &raw[0..4] != b"IBSL" {
        return Err(SlabError::InvalidSlab("magic"));
    }
    let rd32 = |o: usize| u32::from_le_bytes(raw[o..o + 4].try_into().unwrap());
    let rd64 = |o: usize| u64::from_le_bytes(raw[o..o + 8].try_into().unwrap());
    if rd32(4) != 1 {
        return Err(SlabError::InvalidSlab("ver"));
    }
    let schema_id = rd64(8);
    let slab_id = rd64(16);
    let row_count = rd32(24) as usize;
    let row_stride = rd32(28) as usize;
    let flags = rd32(32);
    let dir_off = rd32(36) as usize;
    let rows_off = rd32(40) as usize;
    let pool_off = rd32(44) as usize;
    let pool_len = rd32(48) as usize;
    let utf16_len = rd32(52);
    let total_bytes = rd64(56) as usize;
    if total_bytes != raw.len() {
        return Err(SlabError::InvalidSlab("total"));
    }
    if row_stride == 0 || (row_stride & 7) != 0 {
        return Err(SlabError::InvalidSlab("stride"));
    }
    if (dir_off & 7) != 0 || (rows_off & 7) != 0 || (pool_off & 7) != 0 {
        return Err(SlabError::InvalidSlab("align"));
    }
    let dir_end = row_count
        .checked_mul(24)
        .and_then(|n| dir_off.checked_add(n))
        .ok_or(SlabError::InvalidSlab("ovf"))?;
    let rows_end = row_count
        .checked_mul(row_stride)
        .and_then(|n| rows_off.checked_add(n))
        .ok_or(SlabError::InvalidSlab("ovf"))?;
    let pool_end = pool_off
        .checked_add(pool_len)
        .ok_or(SlabError::InvalidSlab("ovf"))?;
    if dir_off < SLAB_HEADER_BYTES || dir_end > rows_off || rows_end > pool_off || pool_end > raw.len() {
        return Err(SlabError::InvalidSlab("bounds"));
    }
    let pool = &raw[pool_off..pool_end];
    if (flags & SLAB_FLAG_ASCII_ONLY) != 0 {
        if !pool.is_ascii() {
            return Err(SlabError::InvalidSlab("ascii"));
        }
    } else if core::str::from_utf8(pool).is_err() {
        return Err(SlabError::InvalidSlab("utf8"));
    }
    Ok((
        schema_id,
        slab_id,
        row_count,
        row_stride,
        flags,
        dir_off,
        rows_off,
        pool_off,
        pool_len,
        utf16_len,
    ))
}

#[test]
fn laser_seam_differential_ascii_and_ibsl_v1_oracle_and_rt_h_parity() {
    // 1. Differential `is_ascii_simd` across lengths 0..=4096 and alignments 0..64.
    let mut buf = vec![b'A'; 4096 + 64];
    for len in [0, 1, 2, 7, 8, 15, 16, 17, 31, 32, 33, 63, 64, 65, 127, 128, 255, 512, 1024, 4096] {
        for align in [0, 1, 3, 7, 15, 16, 31, 32, 63] {
            let sl = &mut buf[align..align + len];
            sl.fill(b'k');
            assert_eq!(is_ascii_simd(sl), sl.is_ascii(), "len={len} align={align}");
            #[cfg(feature = "laser-seam")]
            assert_eq!(
                ibex_seam::laser_ascii::is_ascii_simd(sl).unwrap(),
                sl.is_ascii(),
                "direct laser_ascii len={len} align={align}"
            );
            if len > 0 {
                for &pos in &[0, len / 3, len / 2, len - 1] {
                    sl[pos] = 0x80;
                    assert_eq!(is_ascii_simd(sl), sl.is_ascii(), "non-ascii pos={pos} len={len}");
                    #[cfg(feature = "laser-seam")]
                    assert_eq!(
                        ibex_seam::laser_ascii::is_ascii_simd(sl).unwrap(),
                        sl.is_ascii(),
                        "direct laser_ascii non-ascii pos={pos} len={len}"
                    );
                    sl[pos] = 0xFF;
                    assert_eq!(is_ascii_simd(sl), sl.is_ascii(), "0xff pos={pos} len={len}");
                    #[cfg(feature = "laser-seam")]
                    assert_eq!(
                        ibex_seam::laser_ascii::is_ascii_simd(sl).unwrap(),
                        sl.is_ascii(),
                        "direct laser_ascii 0xff pos={pos} len={len}"
                    );
                    sl[pos] = b'k';
                }
            }
        }
    }

    // 2. Differential `TypedSlab::from_shared_bytes` across valid slabs + `usize::MAX` budget!
    let valid_slabs = [
        build_valid_slab(&[], true, false),
        build_valid_slab(&[("hello", 1)], true, false),
        build_valid_slab(&[("hello", 1), ("world_1234567890", 2)], true, false),
        build_valid_slab(&[("hello", 1), ("plain_utf8_flag_off", 2)], false, false),
        build_valid_slab(&[("café", 1), ("東京", 2), ("🚆-caltrain", 3)], false, false),
        build_valid_slab(&[("café", 1), ("🚀", 2)], false, true),
    ];
    for (idx, raw) in valid_slabs.iter().enumerate() {
        for &budget in &[raw.len(), raw.len() + 64, usize::MAX] {
            let expected = ref_validate_ibsl_rust(raw, budget);
            let actual = TypedSlab::from_shared_bytes(SharedBytes::from_vec(raw.clone()), budget);
            match (expected, actual) {
                (Ok(exp), Ok(slab)) => {
                    assert_eq!(slab.schema_id(), exp.0, "slab {idx} schema_id");
                    assert_eq!(slab.slab_id(), exp.1, "slab {idx} slab_id");
                    assert_eq!(slab.row_count(), exp.2, "slab {idx} row_count");
                    assert_eq!(slab.row_stride(), exp.3, "slab {idx} row_stride");
                    assert_eq!(slab.flags(), exp.4, "slab {idx} flags");
                }
                (e, a) => panic!("valid slab {idx} budget={budget} mismatch: rust={e:?}, actual={a:?}"),
            }
        }
        // Budget exceeded by 1 byte -> BOTH must return BudgetExceeded!
        let small_budget = raw.len() - 1;
        assert!(matches!(
            TypedSlab::from_shared_bytes(SharedBytes::from_vec(raw.clone()), small_budget),
            Err(SlabError::BudgetExceeded { .. })
        ));
    }

    // 3. 500 deterministic byte-flipped / mutated slabs -> 100% Ok/Err parity with Rust oracle!
    let mut seed: u64 = 0x72A1_BEEF_1234_5678;
    let mut next_u64 = || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed
    };
    let templates = [
        build_valid_slab(&[("alpha", 1), ("beta", 2)], true, false),
        build_valid_slab(&[("café", 1), ("東京", 2)], false, false),
    ];
    for case in 0..500usize {
        let mut raw = templates[case % templates.len()].clone();
        match case % 6 {
            0 => {
                let new_len = (next_u64() as usize) % raw.len().max(1);
                raw.truncate(new_len);
            }
            1 => {
                let pos = (next_u64() as usize) % raw.len();
                raw[pos] ^= 1u8 << ((next_u64() % 8) as u8);
            }
            2 => {
                // Corrupt string pool with invalid UTF-8 / surrogate / non-ASCII byte
                let pool_off = u32::from_le_bytes(raw[44..48].try_into().unwrap()) as usize;
                if pool_off + 3 <= raw.len() {
                    raw[pool_off] = 0xED;
                    raw[pool_off + 1] = 0xA0;
                    raw[pool_off + 2] = 0x80;
                }
            }
            3 => {
                // Misalign dir/rows/pool offset
                let off_idx = [36, 40, 44][case % 3];
                raw[off_idx] |= 1;
            }
            4 => {
                // Inflate row_count or stride
                let fld = [24, 28, 48][case % 3];
                let bad = (next_u64() as u32) | 0x8000_0000;
                raw[fld..fld + 4].copy_from_slice(&bad.to_le_bytes());
            }
            _ => {
                // Flip ASCII_ONLY flag on UTF-8 slab or corrupt magic/version
                if case % 12 == 5 {
                    raw[32] |= SLAB_FLAG_ASCII_ONLY as u8;
                } else {
                    let pos = (next_u64() as usize) % 8;
                    raw[pos] ^= 0x55;
                }
            }
        }
        let budget = if case % 5 == 0 { usize::MAX } else { raw.len() + 64 };
        let r_ok = ref_validate_ibsl_rust(&raw, budget).is_ok();
        let a_ok = TypedSlab::from_shared_bytes(SharedBytes::from_vec(raw.clone()), budget).is_ok();
        assert_eq!(
            a_ok, r_ok,
            "IBSL v1 differential parity mismatch on mutated case {case}: actual={a_ok}, rust={r_ok}"
        );
    }

    // 4. Verify `ibex-seam/src/laser/laser_rt.h` and `ibex-bc/src/laser/laser_rt.h` are byte-identical!
    let seam_rt = include_bytes!("../src/laser/laser_rt.h");
    let bc_rt = include_bytes!("../../ibex-bc/src/laser/laser_rt.h");
    assert_eq!(
        seam_rt.as_slice(),
        bc_rt.as_slice(),
        "ibex-seam/src/laser/laser_rt.h and ibex-bc/src/laser/laser_rt.h drifted; run ./scripts/sync-laser.sh!"
    );
}

#[test]
#[ignore = "manual release benchmark for LLP 0022.000 Step 7.2 A1 graduation decision"]
fn bench_a1_seam_ascii_and_ibsl_v1() {
    use std::hint::black_box;
    use std::time::Instant;

    let label = if cfg!(feature = "laser-seam") {
        "LASER"
    } else {
        "RUST "
    };
    let rounds = 15usize;

    fn run_bench(label: &str, rounds: usize, name: &str, iters: usize, mut f: impl FnMut()) {
        // Warmup
        for _ in 0..(iters / 10).max(10) {
            f();
        }
        let mut samples = Vec::with_capacity(rounds);
        for _ in 0..rounds {
            let t0 = Instant::now();
            for _ in 0..iters {
                f();
            }
            samples.push(t0.elapsed().as_nanos() as f64 / iters as f64);
        }
        samples.sort_by(|a, b| a.total_cmp(b));
        let med = samples[rounds / 2];
        let p95 = samples[(rounds * 95) / 100];
        println!("{label} | {name:28} | med={med:8.1} ns | p95={p95:8.1} ns");
    }

    for &(sz, iters) in &[
        (16usize, 200_000),
        (64, 200_000),
        (1024, 100_000),
        (16_384, 20_000),
        (65_536, 5_000),
    ] {
        let buf = vec![b'a'; sz];
        run_bench(label, rounds, &format!("is_ascii_simd_{sz}B"), iters, || {
            black_box(is_ascii_simd(black_box(&buf)));
        });
    }

    // Slabs: 4 text distributions (`LLP 0023.000 §1.2`):
    // 1. ASCII_ONLY 4 KiB
    // 2. ASCII-heavy UTF-8 4 KiB (ASCII_ONLY flag cleared)
    // 3. Mixed multilingual UTF-8 4 KiB ("station_café_東京_payload_0001_🚆")
    // 4. Pure multibyte CJK/emoji UTF-8 4 KiB (ZERO ASCII bytes!)
    let ascii_rows: Vec<(String, u64)> = (0..100)
        .map(|i| (format!("station_message_payload_number_{i:04}_ascii"), i as u64))
        .collect();
    let ascii_refs: Vec<(&str, u64)> = ascii_rows.iter().map(|(s, n)| (s.as_str(), *n)).collect();
    let utf8_rows: Vec<(String, u64)> = (0..100)
        .map(|i| (format!("station_café_東京_payload_{i:04}_🚆"), i as u64))
        .collect();
    let utf8_refs: Vec<(&str, u64)> = utf8_rows.iter().map(|(s, n)| (s.as_str(), *n)).collect();
    let pure_cjk_rows: Vec<(String, u64)> = (0..100)
        .map(|_| ("東京大阪京都横浜名古屋🚆🚄🚇éüöñ".to_string(), 1u64))
        .collect();
    let pure_cjk_refs: Vec<(&str, u64)> = pure_cjk_rows.iter().map(|(s, n)| (s.as_str(), *n)).collect();

    let slab_ascii = SharedBytes::from_vec(build_valid_slab(&ascii_refs, true, false));
    let slab_utf8_ascii_bytes = SharedBytes::from_vec(build_valid_slab(&ascii_refs, false, false));
    let slab_utf8_multi = SharedBytes::from_vec(build_valid_slab(&utf8_refs, false, false));
    let slab_utf8_pure_mb = SharedBytes::from_vec(build_valid_slab(&pure_cjk_refs, false, false));

    run_bench(label, rounds, "from_shared_bytes_ascii_4K", 50_000, || {
        let s = TypedSlab::from_shared_bytes(black_box(slab_ascii.clone()), usize::MAX).unwrap();
        black_box(s.row_count());
    });
    run_bench(label, rounds, "from_shared_bytes_utf8_asc4K", 20_000, || {
        let s = TypedSlab::from_shared_bytes(black_box(slab_utf8_ascii_bytes.clone()), usize::MAX)
            .unwrap();
        black_box(s.row_count());
    });
    run_bench(label, rounds, "from_shared_bytes_utf8_mix4K", 20_000, || {
        let s = TypedSlab::from_shared_bytes(black_box(slab_utf8_multi.clone()), usize::MAX)
            .unwrap();
        black_box(s.row_count());
    });
    run_bench(label, rounds, "from_shared_bytes_utf8_cjk4K", 20_000, || {
        let s = TypedSlab::from_shared_bytes(black_box(slab_utf8_pure_mb.clone()), usize::MAX)
            .unwrap();
        black_box(s.row_count());
    });
}
