#![cfg(all(feature = "laser-vm-simd", not(miri)))]
//! Phase 12 Step 12.1 (`LLP 0027.000`): Exhaustive scalar-reference & `simd.rs` parity PLUS
//! statistically rigorous paired benchmark spike (medians + IQR across `0 B..64 KiB` including
//! `32..63 B` AVX2 crossover, no-match & early-match inputs, `16 B` vs `32 B` hybrid SWAR
//! threshold, fixed FFI call latency, chunked `> 2 GiB` boundary verification, and end-to-end
//! VM `JSON.stringify` / `String.indexOf` / `RegExp` / escaped `JSON.parse` workloads).

use ibex_vm::laser_vm_simd;
use ibex_vm::simd;
use std::hint::black_box;
use std::time::Instant;

const U32_NOT_FOUND: u32 = 0xFFFF_FFFF;
const CHUNK_2G: usize = 1 << 31;

#[inline]
fn hybrid_find_json_special(bytes: &[u8], thresh: usize) -> usize {
    if bytes.len() < thresh {
        return swar_find_json_special(bytes);
    }
    let mut off = 0usize;
    while off < bytes.len() {
        let end = (off + CHUNK_2G).min(bytes.len());
        let chunk = &bytes[off..end];
        let rel = laser_vm_simd::find_json_special(chunk).expect("no-trap Lean kernel") as usize;
        if rel < chunk.len() {
            return off + rel;
        }
        off = end;
    }
    bytes.len()
}

#[inline]
fn hybrid_is_ascii(bytes: &[u8], thresh: usize) -> bool {
    if bytes.len() < thresh {
        return swar_is_ascii(bytes);
    }
    let mut off = 0usize;
    while off < bytes.len() {
        let end = (off + CHUNK_2G).min(bytes.len());
        if !laser_vm_simd::is_ascii_simd(&bytes[off..end]).expect("no-trap Lean kernel") {
            return false;
        }
        off = end;
    }
    true
}

#[inline]
fn hybrid_find_byte(haystack: &[u8], needle: u8, thresh: usize) -> Option<usize> {
    if haystack.len() < thresh {
        return swar_find_byte(haystack, needle);
    }
    let mut off = 0usize;
    while off < haystack.len() {
        let end = (off + CHUNK_2G).min(haystack.len());
        let rel = laser_vm_simd::find_byte(&haystack[off..end], needle).expect("no-trap Lean kernel");
        if rel != U32_NOT_FOUND {
            return Some(off + rel as usize);
        }
        off = end;
    }
    None
}

#[inline]
fn hybrid_find_byte2(haystack: &[u8], b1: u8, b2: u8, thresh: usize) -> Option<usize> {
    if haystack.len() < thresh {
        return swar_find_byte2(haystack, b1, b2);
    }
    let mut off = 0usize;
    while off < haystack.len() {
        let end = (off + CHUNK_2G).min(haystack.len());
        let rel = laser_vm_simd::find_byte2(&haystack[off..end], b1, b2).expect("no-trap Lean kernel");
        if rel != U32_NOT_FOUND {
            return Some(off + rel as usize);
        }
        off = end;
    }
    None
}

#[inline]
fn hybrid_find_u16_le(bytes: &[u8], needle: u16, thresh_bytes: usize) -> Option<usize> {
    if bytes.len() < thresh_bytes {
        return swar_find_u16_le(bytes, needle);
    }
    let even_len = bytes.len() & !1usize;
    let mut off = 0usize;
    while off < even_len {
        let end = (off + CHUNK_2G).min(even_len);
        let rel = laser_vm_simd::find_u16_le(&bytes[off..end], needle as u32).expect("no-trap Lean kernel");
        if rel != U32_NOT_FOUND {
            return Some((off >> 1) + rel as usize);
        }
        off = end;
    }
    None
}

fn chunked_is_ascii_with_limit(bytes: &[u8], chunk_limit: usize) -> bool {
    let mut off = 0usize;
    while off < bytes.len() {
        let end = (off + chunk_limit).min(bytes.len());
        if !laser_vm_simd::is_ascii_simd(&bytes[off..end]).expect("no-trap Lean kernel") {
            return false;
        }
        off = end;
    }
    true
}

#[inline]
fn hybrid_find_u16_line_term_le(bytes: &[u8], thresh_bytes: usize) -> Option<usize> {
    if bytes.len() < thresh_bytes {
        return scalar_find_u16_line_term_le(bytes);
    }
    let even_len = bytes.len() & !1usize;
    let mut off = 0usize;
    while off < even_len {
        let end = (off + CHUNK_2G).min(even_len);
        let rel = laser_vm_simd::find_u16_line_term_le(&bytes[off..end]).expect("no-trap Lean kernel");
        if rel != U32_NOT_FOUND {
            return Some((off >> 1) + rel as usize);
        }
        off = end;
    }
    None
}

#[inline]
fn hybrid_equal_u8_u16_le(one: &[u8], two_le: &[u8], thresh: usize) -> bool {
    if two_le.len() != one.len() * 2 {
        return false;
    }
    if one.len() < thresh {
        return scalar_equal_u8_u16_le(one, two_le);
    }
    let max_one = CHUNK_2G >> 1;
    let mut off = 0usize;
    while off < one.len() {
        let end = (off + max_one).min(one.len());
        if !laser_vm_simd::equal_u8_u16_le(&one[off..end], &two_le[off * 2..end * 2])
            .expect("no-trap Lean kernel")
        {
            return false;
        }
        off = end;
    }
    true
}

const LO_U8: u64 = 0x0101_0101_0101_0101;
const HI_U8: u64 = 0x8080_8080_8080_8080;
const LO_U16: u64 = 0x0001_0001_0001_0001;
const HI_U16: u64 = 0x8000_8000_8000_8000;

#[inline]
fn swar_find_json_special(bytes: &[u8]) -> usize {
    let len = bytes.len();
    let mut i = 0;
    while i + 8 <= len {
        let w = u64::from_le_bytes(bytes[i..i + 8].try_into().unwrap());
        let lt20 = w.wrapping_sub(0x2020_2020_2020_2020) & !w & HI_U8;
        let xq = w ^ 0x2222_2222_2222_2222;
        let eq_q = xq.wrapping_sub(LO_U8) & !xq & HI_U8;
        let xb = w ^ 0x5c5c_5c5c_5c5c_5c5c;
        let eq_b = xb.wrapping_sub(LO_U8) & !xb & HI_U8;
        let mask = lt20 | eq_q | eq_b;
        if mask != 0 {
            return i + (mask.trailing_zeros() as usize >> 3);
        }
        i += 8;
    }
    while i < len {
        let b = bytes[i];
        if b < 0x20 || b == b'"' || b == b'\\' {
            return i;
        }
        i += 1;
    }
    len
}

#[inline]
fn swar_is_ascii(bytes: &[u8]) -> bool {
    let len = bytes.len();
    if len >= 8 {
        let mut i = 0;
        while i + 8 <= len {
            let w = u64::from_ne_bytes(bytes[i..i + 8].try_into().unwrap());
            if (w & HI_U8) != 0 {
                return false;
            }
            i += 8;
        }
        if i < len && (u64::from_ne_bytes(bytes[len - 8..len].try_into().unwrap()) & HI_U8) != 0 {
            return false;
        }
        return true;
    }
    if len >= 4 {
        let a = u32::from_ne_bytes(bytes[0..4].try_into().unwrap());
        let b = u32::from_ne_bytes(bytes[len - 4..len].try_into().unwrap());
        return ((a | b) & 0x8080_8080) == 0;
    }
    bytes.iter().all(|&b| (b & 0x80) == 0)
}

#[inline]
fn swar_find_byte(haystack: &[u8], needle: u8) -> Option<usize> {
    let len = haystack.len();
    let splat = u64::from_le_bytes([needle; 8]);
    let mut i = 0;
    while i + 8 <= len {
        let w = u64::from_le_bytes(haystack[i..i + 8].try_into().unwrap());
        let x = w ^ splat;
        let m = x.wrapping_sub(LO_U8) & !x & HI_U8;
        if m != 0 {
            return Some(i + (m.trailing_zeros() as usize >> 3));
        }
        i += 8;
    }
    while i < len {
        if haystack[i] == needle {
            return Some(i);
        }
        i += 1;
    }
    None
}

#[inline]
fn swar_find_byte2(haystack: &[u8], b1: u8, b2: u8) -> Option<usize> {
    let len = haystack.len();
    let s1 = u64::from_le_bytes([b1; 8]);
    let s2 = u64::from_le_bytes([b2; 8]);
    let mut i = 0;
    while i + 8 <= len {
        let w = u64::from_le_bytes(haystack[i..i + 8].try_into().unwrap());
        let x1 = w ^ s1;
        let m1 = x1.wrapping_sub(LO_U8) & !x1 & HI_U8;
        let x2 = w ^ s2;
        let m2 = x2.wrapping_sub(LO_U8) & !x2 & HI_U8;
        let m = m1 | m2;
        if m != 0 {
            return Some(i + (m.trailing_zeros() as usize >> 3));
        }
        i += 8;
    }
    while i < len {
        let b = haystack[i];
        if b == b1 || b == b2 {
            return Some(i);
        }
        i += 1;
    }
    None
}

#[inline]
fn swar_find_u16_le(bytes: &[u8], needle: u16) -> Option<usize> {
    let units = bytes.len() / 2;
    let splat = (needle as u64).wrapping_mul(LO_U16);
    let mut i = 0;
    while i + 4 <= units {
        let off = i * 2;
        let w = u64::from_le_bytes(bytes[off..off + 8].try_into().unwrap());
        let x = w ^ splat;
        let m = x.wrapping_sub(LO_U16) & !x & HI_U16;
        if m != 0 {
            return Some(i + (m.trailing_zeros() as usize >> 4));
        }
        i += 4;
    }
    while i < units {
        let off = i * 2;
        if u16::from_le_bytes([bytes[off], bytes[off + 1]]) == needle {
            return Some(i);
        }
        i += 1;
    }
    None
}

#[inline]
fn scalar_find_u16_line_term_le(bytes: &[u8]) -> Option<usize> {
    let units = bytes.len() / 2;
    for i in 0..units {
        let u = u16::from_le_bytes([bytes[i * 2], bytes[i * 2 + 1]]);
        if u == 0x000A || u == 0x000D || u == 0x2028 || u == 0x2029 {
            return Some(i);
        }
    }
    None
}

#[inline]
fn scalar_equal_u8_u16_le(one: &[u8], two_le: &[u8]) -> bool {
    for (i, &b) in one.iter().enumerate() {
        let u = u16::from_le_bytes([two_le[i * 2], two_le[i * 2 + 1]]);
        if (b as u16) != u {
            return false;
        }
    }
    true
}

#[test]
fn step_121_exhaustive_scalar_and_simd_rs_parity_including_odd_utf16le_and_multi_match() {
    // 1. Odd-length UTF-16LE alignment edge case (Astra #1): 17-byte buffer where bytes [15, 16]
    //    form a phantom code unit if an overlapping tail load started at byte 1 (`17 - 16 = 1`)!
    let odd17 = [
        0x41u8, 0x00, 0x41, 0x00, 0x41, 0x00, 0x41, 0x00, 0x41, 0x00, 0x41, 0x00, 0x41, 0x00,
        0x41, 0x0A, 0x00,
    ];
    assert_eq!(simd::find_u16_le_bytes_simd(&odd17, 0x000A), None);
    assert_eq!(hybrid_find_u16_le(&odd17, 0x000A, 0), None);
    assert_eq!(simd::find_u16_line_term_le_bytes_simd(&odd17), None);
    assert_eq!(hybrid_find_u16_line_term_le(&odd17, 0), None);
    for &len in &[1usize, 3, 15, 17, 19, 31, 33, 63, 65, 97] {
        let mut buf = vec![0x41u8; len];
        for i in (1..len).step_by(2) {
            buf[i] = 0x00;
        }
        if len >= 2 {
            buf[len - 2] = 0x0A;
            buf[len - 1] = 0x00;
        }
        assert_eq!(
            hybrid_find_u16_le(&buf, 0x000A, 0),
            simd::find_u16_le_bytes_simd(&buf, 0x000A),
            "odd len={len} find_u16_le"
        );
        assert_eq!(
            hybrid_find_u16_line_term_le(&buf, 0),
            simd::find_u16_line_term_le_bytes_simd(&buf),
            "odd len={len} find_u16_line_term_le"
        );
    }

    // 2. Multi-match ordering inside 64B chunks (Astra #1): verify Laser ALWAYS returns FIRST match!
    for first in 0..80 {
        for second in [first + 1, first + 15, first + 16, first + 32, first + 48] {
            let mut buf = vec![b'z'; 140];
            buf[first] = b'\\';
            buf[second] = b'"';
            assert_eq!(hybrid_find_json_special(&buf, 0), first, "json {first}/{second}");
            assert_eq!(hybrid_find_byte(&buf, b'\\', 0), Some(first), "byte {first}/{second}");
            assert_eq!(hybrid_find_byte2(&buf, b'"', b'\\', 0), Some(first), "byte2 {first}/{second}");
        }
    }

    // 3. Exhaustive alignments (0..32), lengths (0..97), and edge bytes across ALL 7 kernels!
    let edge_bytes: &[u8] = &[0x00, 0x01, 0x0A, 0x0D, 0x1F, 0x20, 0x22, 0x5C, 0x7F, 0x80, 0xFE, 0xFF];
    let mut backing = [b'a'; 256];
    for align in 0..32 {
        for &len in &[0usize, 1, 7, 8, 15, 16, 17, 31, 32, 33, 48, 63, 64, 65, 97] {
            let s = &mut backing[align..align + len];
            s.fill(b'x');
            assert_eq!(hybrid_find_json_special(s, 0), simd::find_json_special(s));
            assert_eq!(hybrid_is_ascii(s, 0), simd::is_ascii_simd(s));
            assert_eq!(hybrid_find_byte(s, b'"', 0), simd::find_byte_simd(s, b'"'));
            assert_eq!(hybrid_find_byte2(s, b'\n', b'\r', 0), simd::find_byte2_simd(s, b'\n', b'\r'));
            for pos in [0, len / 3, len / 2, len.saturating_sub(1)] {
                if pos < len {
                    for &eb in edge_bytes {
                        s[pos] = eb;
                        assert_eq!(hybrid_find_json_special(s, 0), simd::find_json_special(s));
                        assert_eq!(hybrid_is_ascii(s, 0), simd::is_ascii_simd(s));
                        assert_eq!(hybrid_find_byte(s, eb, 0), simd::find_byte_simd(s, eb));
                        assert_eq!(hybrid_find_byte2(s, b'\n', eb, 0), simd::find_byte2_simd(s, b'\n', eb));
                        s[pos] = b'x';
                    }
                }
            }
        }
    }

    // 4. Exhaustive `equal_u8_u16_le` across alignments & lengths including high-byte diff & mismatch length!
    assert!(hybrid_equal_u8_u16_le(&[], &[], 0));
    assert!(!hybrid_equal_u8_u16_le(b"a", b"a", 0));
    let mut b1 = [0u8; 200];
    let mut b2 = [0u8; 400];
    for align1 in [0usize, 1, 7, 15] {
        for align2 in [0usize, 1, 2, 15] {
            for &len in &[0usize, 1, 15, 16, 17, 31, 32, 33, 48, 64, 65, 97] {
                let one = &mut b1[align1..align1 + len];
                let two = &mut b2[align2..align2 + len * 2];
                for i in 0..len {
                    let v = ((i * 37 + 13) & 0xFF) as u8;
                    one[i] = v;
                    two[i * 2] = v;
                    two[i * 2 + 1] = 0;
                }
                assert_eq!(hybrid_equal_u8_u16_le(one, two, 0), simd::equal_u8_u16_le_simd(one, two));
                if len > 0 {
                    for pos in [0, len / 2, len - 1] {
                        two[pos * 2] ^= 1;
                        assert!(!hybrid_equal_u8_u16_le(one, two, 0));
                        two[pos * 2] ^= 1;
                        two[pos * 2 + 1] = 1;
                        assert!(!hybrid_equal_u8_u16_le(one, two, 0));
                        two[pos * 2 + 1] = 0;
                    }
                }
            }
        }
    }

    // 5. Verify chunked multi-call boundary parity (`> 2 GiB` chunk loop logic) & `&[u16]` parity!
    {
        let mut big = vec![b'x'; 260];
        assert!(chunked_is_ascii_with_limit(&big, 64));
        assert!(chunked_is_ascii_with_limit(&big, 73));
        for pos in [0, 63, 64, 65, 72, 73, 127, 128, 259] {
            big[pos] = 0x80;
            assert!(!chunked_is_ascii_with_limit(&big, 64), "chunk64 pos={pos}");
            assert!(!chunked_is_ascii_with_limit(&big, 73), "chunk73 pos={pos}");
            big[pos] = b'x';
        }
        #[cfg(target_endian = "little")]
        {
            let mut u16_buf = vec![0x0041u16; 70];
            for pos in [0, 7, 8, 15, 16, 31, 32, 69] {
                u16_buf[pos] = 0x2028;
                let mut as_bytes = Vec::with_capacity(u16_buf.len() * 2);
                for &u in &u16_buf {
                    as_bytes.extend_from_slice(&u.to_le_bytes());
                }
                assert_eq!(
                    hybrid_find_u16_le(&as_bytes, 0x2028, 0),
                    simd::find_u16_simd(&u16_buf, 0x2028),
                    "find_u16_simd pos={pos}"
                );
                u16_buf[pos] = 0x0041;
            }
        }
    }
}

fn bench_ns_per_call<F: FnMut()>(iters: usize, mut f: F) -> f64 {
    for _ in 0..(iters / 10).max(16) {
        f();
    }
    let t0 = Instant::now();
    for _ in 0..iters {
        f();
    }
    t0.elapsed().as_nanos() as f64 / iters as f64
}

fn paired_median_iqr<R: FnMut(), L: FnMut()>(
    trials: usize,
    iters: usize,
    mut rust_fn: R,
    mut laser_fn: L,
) -> (f64, f64, f64, f64) {
    let mut rs = Vec::with_capacity(trials);
    let mut ls = Vec::with_capacity(trials);
    for t in 0..trials {
        if t & 1 == 0 {
            rs.push(bench_ns_per_call(iters, &mut rust_fn));
            ls.push(bench_ns_per_call(iters, &mut laser_fn));
        } else {
            ls.push(bench_ns_per_call(iters, &mut laser_fn));
            rs.push(bench_ns_per_call(iters, &mut rust_fn));
        }
    }
    rs.sort_by(|a, b| a.total_cmp(b));
    ls.sort_by(|a, b| a.total_cmp(b));
    let r_med = rs[trials / 2];
    let l_med = ls[trials / 2];
    let r_iqr = rs[(trials * 3) / 4] - rs[trials / 4];
    let l_iqr = ls[(trials * 3) / 4] - ls[trials / 4];
    (r_med, l_med, r_iqr, l_iqr)
}

#[test]
#[ignore = "Empirical Phase 12 Step 12.1 benchmark spike; run explicitly with --release -- --ignored --nocapture"]
fn bench_step_121_avx2_vs_laser_v128_spike() {
    let trials = 9usize;

    let empty: &[u8] = &[];
    let (r0, l0, _, _) = paired_median_iqr(
        trials,
        2_000_000,
        || { black_box(simd::is_ascii_simd(black_box(empty))); },
        || { black_box(laser_vm_simd::is_ascii_simd(black_box(empty)).unwrap()); },
    );
    eprintln!(
        "\n[Fixed FFI call overhead (0 B)] Rust inline={r0:.2} ns | Laser C FFI={l0:.2} ns (delta={:+.2} ns)",
        l0 - r0
    );

    let lens: &[usize] = &[8, 15, 16, 24, 32, 48, 63, 64, 128, 256, 1024, 4096, 16384, 65536];
    let iters_for = |len: usize| -> usize {
        if len <= 64 {
            200_000
        } else if len <= 1024 {
            50_000
        } else if len <= 16384 {
            10_000
        } else {
            3_000
        }
    };

    for &(label, mode) in &[
        ("find_json_special (no-match, thr=16)", 0u8),
        ("find_json_special (mid-match, thr=16)", 1u8),
        ("find_byte (no-match, thr=16)", 4u8),
        ("find_byte2 (no-match, thr=16)", 5u8),
        ("find_u16_le (no-match, thr=16B)", 6u8),
        ("find_u16_line_term_le (no-match, thr=16B)", 7u8),
        ("equal_u8_u16_le (all-equal, thr=16)", 8u8),
    ] {
        eprintln!("\n=== {label} ===");
        eprintln!(
            "{:>7} | {:>10} | {:>10} | {:>8} | {:>9} | {:>13}",
            "len", "Rust (ns)", "Laser (ns)", "Ratio", "Delta", "IQR (R/L)"
        );
        for &len in lens {
            let iters = iters_for(len);
            let mut buf = vec![b'a'; len];
            if mode == 1 && len > 0 {
                buf[len / 2] = b'"';
            }
            let mut two = vec![0u8; len * 2];
            for i in 0..len {
                two[i * 2] = buf[i];
            }
            let (rm, lm, riqr, liqr) = match mode {
                0 | 1 => paired_median_iqr(
                    trials,
                    iters,
                    || { black_box(simd::find_json_special(black_box(&buf))); },
                    || { black_box(hybrid_find_json_special(black_box(&buf), 16)); },
                ),
                4 => paired_median_iqr(
                    trials,
                    iters,
                    || { black_box(simd::find_byte_simd(black_box(&buf), b'Z')); },
                    || { black_box(hybrid_find_byte(black_box(&buf), b'Z', 16)); },
                ),
                5 => paired_median_iqr(
                    trials,
                    iters,
                    || { black_box(simd::find_byte2_simd(black_box(&buf), b'\n', b'\r')); },
                    || { black_box(hybrid_find_byte2(black_box(&buf), b'\n', b'\r', 16)); },
                ),
                6 => paired_median_iqr(
                    trials,
                    iters,
                    || { black_box(simd::find_u16_le_bytes_simd(black_box(&two), 0x2028)); },
                    || { black_box(hybrid_find_u16_le(black_box(&two), 0x2028, 16)); },
                ),
                7 => paired_median_iqr(
                    trials,
                    iters,
                    || { black_box(simd::find_u16_line_term_le_bytes_simd(black_box(&two))); },
                    || { black_box(hybrid_find_u16_line_term_le(black_box(&two), 16)); },
                ),
                _ => paired_median_iqr(
                    trials,
                    iters,
                    || { black_box(simd::equal_u8_u16_le_simd(black_box(&buf), black_box(&two))); },
                    || { black_box(hybrid_equal_u8_u16_le(black_box(&buf), black_box(&two), 16)); },
                ),
            };
            eprintln!(
                "{:>7} | {:>10.2} | {:>10.2} | {:>7.3}x | {:>+8.2}ns | {:>5.2}/{:<5.2}",
                len,
                rm,
                lm,
                lm / rm,
                lm - rm,
                riqr,
                liqr
            );
        }
    }
}

#[inline]
fn swar_scan_json_string_ascii(bytes: &[u8]) -> (usize, bool) {
    let len = bytes.len();
    let mut i = 0usize;
    let mut hi_acc: u64 = 0;
    while i + 8 <= len {
        let w = u64::from_le_bytes(bytes[i..i + 8].try_into().unwrap());
        let lt20 = w.wrapping_sub(0x2020_2020_2020_2020) & !w & HI_U8;
        let xq = w ^ 0x2222_2222_2222_2222;
        let eq_q = xq.wrapping_sub(LO_U8) & !xq & HI_U8;
        let xb = w ^ 0x5c5c_5c5c_5c5c_5c5c;
        let eq_b = xb.wrapping_sub(LO_U8) & !xb & HI_U8;
        let mask = lt20 | eq_q | eq_b;
        if mask != 0 {
            let tz = mask.trailing_zeros() as usize >> 3;
            let prefix_mask = if tz == 0 { 0u64 } else { u64::MAX >> (64 - tz * 8) };
            let all_ascii = ((hi_acc | (w & prefix_mask)) & HI_U8) == 0;
            return (i + tz, all_ascii);
        }
        hi_acc |= w;
        i += 8;
    }
    let mut ascii = (hi_acc & HI_U8) == 0;
    while i < len {
        let b = bytes[i];
        if b < 0x20 || b == b'"' || b == b'\\' {
            return (i, ascii);
        }
        if (b & 0x80) != 0 {
            ascii = false;
        }
        i += 1;
    }
    (len, ascii)
}

/// Hybrid `scan_json_string_ascii` with `peel_bytes` safe-Rust `u64` SWAR prefix peel
/// (Astra #2 + Neon #3: `json.rs:735` passes `&self.bytes[start..]`, the entire remaining document!)
/// followed by `2 GiB`-chunked Lean-certified 64B-unrolled Laser `v128` kernel!
#[inline]
fn hybrid_scan_json_string_ascii(bytes: &[u8], peel_bytes: usize) -> (usize, bool) {
    let len = bytes.len();
    let peel = peel_bytes.min(len);
    let mut i = 0usize;
    let mut hi_acc: u64 = 0;
    while i + 8 <= peel {
        let w = u64::from_le_bytes(bytes[i..i + 8].try_into().unwrap());
        let lt20 = w.wrapping_sub(0x2020_2020_2020_2020) & !w & HI_U8;
        let xq = w ^ 0x2222_2222_2222_2222;
        let eq_q = xq.wrapping_sub(LO_U8) & !xq & HI_U8;
        let xb = w ^ 0x5c5c_5c5c_5c5c_5c5c;
        let eq_b = xb.wrapping_sub(LO_U8) & !xb & HI_U8;
        let mask = lt20 | eq_q | eq_b;
        if mask != 0 {
            let tz = mask.trailing_zeros() as usize >> 3;
            let prefix_mask = if tz == 0 { 0u64 } else { u64::MAX >> (64 - tz * 8) };
            let all_ascii = ((hi_acc | (w & prefix_mask)) & HI_U8) == 0;
            return (i + tz, all_ascii);
        }
        hi_acc |= w;
        i += 8;
    }
    let mut all_ascii = (hi_acc & HI_U8) == 0;
    if len - i < 16 {
        while i < len {
            let b = bytes[i];
            if b < 0x20 || b == b'"' || b == b'\\' {
                return (i, all_ascii);
            }
            if (b & 0x80) != 0 {
                all_ascii = false;
            }
            i += 1;
        }
        return (len, all_ascii);
    }
    let mut off = i;
    while off < len {
        let end = (off + CHUNK_2G).min(len);
        let chunk = &bytes[off..end];
        let res = laser_vm_simd::scan_json_string_ascii(chunk).expect("no-trap Lean kernel");
        all_ascii &= res.all_ascii != 0;
        let rel = res.pos as usize;
        if rel < chunk.len() {
            return (off + rel, all_ascii);
        }
        off = end;
    }
    (len, all_ascii)
}

fn chunked_scan_json_with_limit(bytes: &[u8], chunk_limit: usize) -> (usize, bool) {
    let mut off = 0usize;
    let mut all_ascii = true;
    while off < bytes.len() {
        let end = (off + chunk_limit).min(bytes.len());
        let chunk = &bytes[off..end];
        let res = laser_vm_simd::scan_json_string_ascii(chunk).expect("no-trap Lean kernel");
        all_ascii &= res.all_ascii != 0;
        let rel = res.pos as usize;
        if rel < chunk.len() {
            return (off + rel, all_ascii);
        }
        off = end;
    }
    (bytes.len(), all_ascii)
}

fn chunked_equal_u8_u16_with_limit(one: &[u8], two_le: &[u8], max_one_chunk: usize) -> bool {
    if two_le.len() != one.len().saturating_mul(2) {
        return false;
    }
    let mut off = 0usize;
    while off < one.len() {
        let end = (off + max_one_chunk).min(one.len());
        if !laser_vm_simd::equal_u8_u16_le(&one[off..end], &two_le[off * 2..end * 2])
            .expect("no-trap Lean kernel")
        {
            return false;
        }
        off = end;
    }
    true
}

#[test]
fn step_131b_scan_json_string_ascii_and_paired_chunking_exhaustive_parity() {
    // Exhaustive alignments, lengths, non-ASCII before/after quote, and reduced-chunk boundaries!
    let mut buf = [b'x'; 260];
    for align in [0usize, 1, 7, 15, 16] {
        for &len in &[0usize, 1, 7, 8, 9, 15, 16, 17, 24, 31, 32, 33, 48, 63, 64, 65, 80, 129] {
            let s = &mut buf[align..align + len];
            s.fill(b'a');
            let want = swar_scan_json_string_ascii(s);
            assert_eq!(hybrid_scan_json_string_ascii(s, 0), want, "no-special align={align} len={len}");
            assert_eq!(hybrid_scan_json_string_ascii(s, 16), want, "peel16 align={align} len={len}");
            assert_eq!(hybrid_scan_json_string_ascii(s, 32), want, "peel32 align={align} len={len}");
            assert_eq!(chunked_scan_json_with_limit(s, 37), want, "chunk37 align={align} len={len}");
            if len > 0 {
                for pos in [0, 1, len / 3, len / 2, len - 1] {
                    if pos < len {
                        for &sp in &[0x00u8, 0x1F, b'"', b'\\'] {
                            s[pos] = sp;
                            let w = swar_scan_json_string_ascii(s);
                            assert_eq!(hybrid_scan_json_string_ascii(s, 0), w);
                            assert_eq!(hybrid_scan_json_string_ascii(s, 16), w);
                            assert_eq!(chunked_scan_json_with_limit(s, 37), w);
                            // Non-ASCII BEFORE special -> all_ascii = false!
                            if pos > 0 {
                                s[pos - 1] = 0xC3;
                                let w2 = swar_scan_json_string_ascii(s);
                                assert!(!w2.1);
                                assert_eq!(hybrid_scan_json_string_ascii(s, 0), w2);
                                assert_eq!(hybrid_scan_json_string_ascii(s, 16), w2);
                                assert_eq!(chunked_scan_json_with_limit(s, 37), w2);
                                s[pos - 1] = b'a';
                            }
                            // Non-ASCII AFTER special (even inside the same 16B vector!) -> all_ascii = true!
                            if pos + 1 < len {
                                s[pos + 1] = 0xFF;
                                let w3 = swar_scan_json_string_ascii(s);
                                assert!(w3.1);
                                assert_eq!(hybrid_scan_json_string_ascii(s, 0), w3);
                                assert_eq!(hybrid_scan_json_string_ascii(s, 16), w3);
                                assert_eq!(chunked_scan_json_with_limit(s, 37), w3);
                                s[pos + 1] = b'a';
                            }
                            s[pos] = b'a';
                        }
                    }
                }
            }
        }
    }
    // Paired narrow/wide chunking parity for equal_u8_u16_le (1 GiB / 2 GiB logic exercised at 64B & 73B!)
    let one: Vec<u8> = (0..260).map(|i| ((i * 29 + 7) & 0xFF) as u8).collect();
    let mut two = vec![0u8; 520];
    for (i, &b) in one.iter().enumerate() {
        two[i * 2] = b;
    }
    assert!(chunked_equal_u8_u16_with_limit(&one, &two, 64));
    assert!(chunked_equal_u8_u16_with_limit(&one, &two, 73));
    for pos in [0, 63, 64, 72, 73, 128, 259] {
        two[pos * 2 + 1] = 1;
        assert!(!chunked_equal_u8_u16_with_limit(&one, &two, 64));
        assert!(!chunked_equal_u8_u16_with_limit(&one, &two, 73));
        two[pos * 2 + 1] = 0;
    }
}

#[test]
#[ignore = "Phase 13 Step 13.1b empirical spike: scan_json_string_ascii (distance-to-special in 16KiB doc!) & equal_u8_u16_le"]
fn bench_step_131b_json_scan_and_equal_u8_u16_spike() {
    let trials = 9usize;

    // 1. Delimited JSON scanner inside a 16 KiB remaining-document buffer (`json.rs:735` reality!)
    //    Compare incumbent Rust SSE2 (`ibex_vm::json::scan_json_string_ascii` via live JSON.parse or
    //    direct SSE2 mirror) vs Hybrid Laser (peel=0, peel=16, peel=32)!
    let doc_len = 16384usize;
    let distances: &[usize] = &[0, 3, 7, 12, 15, 16, 20, 31, 32, 48, 64, 128, 256, 1024, 4096, 16383];

    #[cfg(target_arch = "x86_64")]
    #[inline]
    unsafe fn incumbent_scan_json_sse2(bytes: &[u8]) -> (usize, bool) {
        use core::arch::x86_64::*;
        let len = bytes.len();
        let ptr = bytes.as_ptr();
        unsafe {
            let v_quote = _mm_set1_epi8(b'"' as i8);
            let v_bslash = _mm_set1_epi8(b'\\' as i8);
            let v_1f = _mm_set1_epi8(0x1f);
            let mut i = 0usize;
            let mut non_ascii = false;
            while i + 16 <= len {
                let v = _mm_loadu_si128(ptr.add(i) as *const __m128i);
                let lt20 = _mm_andnot_si128(
                    _mm_cmpgt_epi8(v, v_1f),
                    _mm_cmpgt_epi8(v, _mm_set1_epi8(-1)),
                );
                let special = _mm_or_si128(
                    lt20,
                    _mm_or_si128(_mm_cmpeq_epi8(v, v_quote), _mm_cmpeq_epi8(v, v_bslash)),
                );
                let smask = _mm_movemask_epi8(special) as u32;
                let himask = _mm_movemask_epi8(v) as u32;
                if smask != 0 {
                    let tz = smask.trailing_zeros();
                    let before_mask = (1u32 << tz) - 1;
                    return (i + tz as usize, !non_ascii && (himask & before_mask) == 0);
                }
                if himask != 0 {
                    non_ascii = true;
                }
                i += 16;
            }
            let (tail_rel, tail_ascii) = swar_scan_json_string_ascii(&bytes[i..]);
            (i + tail_rel, !non_ascii && tail_ascii)
        }
    }

    for &(label, peel) in &[
        ("scan_json_string_ascii (16KiB doc, peel=0, 16B-first)", 0usize),
        ("scan_json_string_ascii (16KiB doc, peel=8B SWAR + 16B-first)", 8usize),
        ("scan_json_string_ascii (16KiB doc, peel=16B SWAR + 16B-first)", 16usize),
    ] {
        eprintln!("\n=== {label} ===");
        eprintln!("{:>7} | {:>10} | {:>10} | {:>8} | {:>9} | {:>13}", "dist", "Rust (ns)", "Laser (ns)", "Ratio", "Delta", "IQR (R/L)");
        for &dist in distances {
            let mut buf = vec![b'a'; doc_len];
            buf[dist] = b'"';
            let iters = if dist <= 64 { 200_000 } else if dist <= 1024 { 50_000 } else { 10_000 };
            let (rm, lm, riqr, liqr) = paired_median_iqr(
                trials,
                iters,
                || {
                    #[cfg(target_arch = "x86_64")]
                    black_box(unsafe { incumbent_scan_json_sse2(black_box(&buf)) });
                    #[cfg(not(target_arch = "x86_64"))]
                    black_box(swar_scan_json_string_ascii(black_box(&buf)));
                },
                || { black_box(hybrid_scan_json_string_ascii(black_box(&buf), peel)); },
            );
            eprintln!(
                "{:>7} | {:>10.2} | {:>10.2} | {:>7.3}x | {:>+8.2}ns | {:>5.2}/{:<5.2}",
                dist, rm, lm, lm / rm, lm - rm, riqr, liqr
            );
        }
    }

    // 2. Quick end-to-end `JSON.parse` baseline on BOTH short-value API arrays AND long-string payloads!
    use ibex_compile::{CompileOptions, compile_source};
    use ibex_vm::{Vm, VmConfig};
    for &(name, src) in &[
        (
            "json_parse_short_api_array",
            r#"
            "use strict";
            const items = [];
            for (let i = 0; i < 200; i++) {
                items.push({ id: "usr_" + i, status: "active", role: "member", tag: "v1_ok" });
            }
            const raw = JSON.stringify(items);
            let total = 0;
            for (let r = 0; r < 150; r++) {
                total += JSON.parse(raw).length;
            }
            globalThis.__out = total;
            "#,
        ),
        (
            "json_parse_medium_api_array",
            r#"
            "use strict";
            const items = [];
            for (let i = 0; i < 200; i++) {
                items.push({
                    uuid: "550e8400-e29b-41d4-a716-44665544" + String(i).padStart(4, "0"),
                    email: "user_" + i + "@example-domain.org",
                    ts: "2026-12-12T16:15:00.000Z",
                });
            }
            const raw = JSON.stringify(items);
            let total = 0;
            for (let r = 0; r < 150; r++) {
                total += JSON.parse(raw).length;
            }
            globalThis.__out = total;
            "#,
        ),
        (
            "json_parse_long_strings",
            r#"
            "use strict";
            const raw = JSON.stringify({
                s1: "abcdefghijklmnopqrstuvwxyz0123456789_".repeat(120),
                s2: "ABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789_".repeat(120),
                s3: "hello_world_long_json_payload_value__".repeat(120),
                s4: "utf8_caf\u00e9_".repeat(400),
            });
            let total = 0;
            for (let r = 0; r < 600; r++) {
                const o = JSON.parse(raw);
                total += o.s1.length + o.s4.length;
            }
            globalThis.__out = total;
            "#,
        ),
    ] {
        let ibc = compile_source(
            src,
            &CompileOptions {
                filename: format!("{name}.js"),
                is_typescript: false,
                ..Default::default()
            },
        )
        .expect("compile");
        let mut ts = Vec::new();
        for _ in 0..7 {
            let mut vm = Vm::new(VmConfig::default()).expect("Vm::new");
            let t0 = Instant::now();
            vm.run_module(ibc.clone()).expect("run");
            ts.push(t0.elapsed().as_secs_f64() * 1000.0);
            black_box(vm.get_global("__out"));
        }
        ts.sort_by(|a, b| a.total_cmp(b));
        eprintln!(
            "  [JSON.parse e2e {name:28}] median={:.2}ms (all={:?})",
            ts[3],
            ts.iter().map(|t| format!("{t:.2}")).collect::<Vec<_>>()
        );
    }
}

#[test]
#[ignore = "End-to-end VM JSON.stringify / String / RegExp / escaped JSON.parse timing for Phase 12.1"]
fn bench_step_121_end_to_end_vm_workloads() {
    use ibex_compile::{CompileOptions, compile_source};
    use ibex_vm::{Vm, VmConfig};

    let workloads: &[(&str, &str)] = &[
        (
            "json_stringify_ascii_and_escaped",
            r#"
            "use strict";
            const big = "abcdefghijklmnopqrstuvwxyz0123456789_".repeat(120);
            const esc = ("hello \"world\" \\ line\n" + "abcdefghij".repeat(20)).repeat(20);
            const obj = { a: big, b: esc, c: [big, esc, big], d: "short_key" };
            let total = 0;
            for (let i = 0; i < 400; i++) {
                total += JSON.stringify(obj).length;
            }
            globalThis.__out = total;
            "#,
        ),
        (
            "string_indexof_and_regexp_scan",
            r#"
            "use strict";
            const hay = "a".repeat(4000) + "needle\n" + "b".repeat(4000);
            const re = /needle/m;
            let hits = 0;
            for (let i = 0; i < 2000; i++) {
                hits += hay.indexOf("needle") + (re.test(hay) ? 1 : 0);
            }
            globalThis.__out = hits;
            "#,
        ),
        (
            "json_parse_escaped_strings",
            r#"
            "use strict";
            const raw = JSON.stringify({
                k1: "a".repeat(2000) + "\\\"quoted\\\"\n" + "b".repeat(2000),
                k2: "short",
                arr: ["x".repeat(500), "y".repeat(500) + "\t\n"],
            });
            let total = 0;
            for (let i = 0; i < 600; i++) {
                total += JSON.parse(raw).k1.length;
            }
            globalThis.__out = total;
            "#,
        ),
    ];

    for &(name, src) in workloads {
        let ibc = compile_source(
            src,
            &CompileOptions {
                filename: format!("{name}.js"),
                is_typescript: false,
                ..Default::default()
            },
        )
        .expect("compile workload");
        let mut times = Vec::new();
        for _ in 0..5 {
            let mut vm = Vm::new(VmConfig::default()).expect("Vm::new");
            let t0 = Instant::now();
            vm.run_module(ibc.clone()).expect("run_module");
            times.push(t0.elapsed().as_secs_f64() * 1000.0);
            black_box(vm.get_global("__out"));
        }
        times.sort_by(|a, b| a.total_cmp(b));
        eprintln!(
            "  [VM e2e {name:34}] median={:.2}ms (all={:?})",
            times[2],
            times.iter().map(|t| format!("{t:.2}")).collect::<Vec<_>>()
        );
    }
}

/// Phase 15 Step 15.2 empirical Two-TU AVX2 + baseline SSE2 benchmark spike across all 5 search
/// kernel families (`0..64 KiB`, `16, 24, 31, 32, 48, 63, 64, 96, 128, 160, 256, 1024..65536 B`,
/// no-match, mid-match, and early-match, testing both `< 16 B` and `< 32 B` SWAR thresholds!).
#[test]
#[ignore = "Phase 15 Step 15.2 Two-TU AVX2 + forced-SSE2 spike; run with taskset -c 2 cargo test --release -p ibex-vm --test laser_vm_simd_spike bench_step_152 -- --ignored --nocapture"]
fn bench_step_152_v256_two_tu_avx2_and_sse2_spike() {
    use ibex_vm::laser_vm_simd_dispatch as disp;

    let trials = 15usize;
    let lens: &[usize] = &[8, 15, 16, 24, 31, 32, 48, 63, 64, 96, 128, 160, 256, 1024, 4096, 16384, 65536];
    let iters_for = |len: usize| -> usize {
        if len <= 64 {
            200_000
        } else if len <= 256 {
            100_000
        } else if len <= 1024 {
            50_000
        } else if len <= 16384 {
            10_000
        } else {
            3_000
        }
    };

    eprintln!("\n[Step 15.2 host AVX2 detected = {}]", disp::has_avx2());

    // 1. Verify exact parity between AVX2 Two-TU, baseline SSE2 Two-TU, and incumbent simd.rs across
    //    all boundaries (0..260), alignments (0..64), early/mid/last/multi matches, and odd UTF-16LE!
    for len in 0..=260usize {
        let mut buf = vec![b'a'; len];
        assert_eq!(disp::find_json_special(&buf, 16, false), simd::find_json_special(&buf));
        assert_eq!(disp::find_json_special(&buf, 16, true), simd::find_json_special(&buf));
        assert_eq!(disp::find_byte(&buf, b'Z', 16, false), simd::find_byte_simd(&buf, b'Z'));
        assert_eq!(disp::find_byte(&buf, b'Z', 16, true), simd::find_byte_simd(&buf, b'Z'));
        assert_eq!(disp::find_byte2(&buf, b'\n', b'\r', 16, false), simd::find_byte2_simd(&buf, b'\n', b'\r'));
        assert_eq!(disp::find_byte2(&buf, b'\n', b'\r', 16, true), simd::find_byte2_simd(&buf, b'\n', b'\r'));
        assert_eq!(disp::find_u16_le(&buf, 0x2028, 16, false), simd::find_u16_le_bytes_simd(&buf, 0x2028));
        assert_eq!(disp::find_u16_le(&buf, 0x2028, 16, true), simd::find_u16_le_bytes_simd(&buf, 0x2028));
        assert_eq!(disp::find_u16_line_term_le(&buf, 16, false), simd::find_u16_line_term_le_bytes_simd(&buf));
        assert_eq!(disp::find_u16_line_term_le(&buf, 16, true), simd::find_u16_line_term_le_bytes_simd(&buf));
        if len > 0 {
            for pos in [0, len / 2, len - 1] {
                buf[pos] = b'"';
                assert_eq!(disp::find_json_special(&buf, 16, false), pos, "json len={len} pos={pos}");
                assert_eq!(disp::find_json_special(&buf, 16, true), pos, "json sse2 len={len} pos={pos}");
                buf[pos] = b'Z';
                assert_eq!(disp::find_byte(&buf, b'Z', 16, false), Some(pos));
                assert_eq!(disp::find_byte(&buf, b'Z', 16, true), Some(pos));
                buf[pos] = b'\r';
                assert_eq!(disp::find_byte2(&buf, b'\n', b'\r', 16, false), Some(pos));
                assert_eq!(disp::find_byte2(&buf, b'\n', b'\r', 16, true), Some(pos));
                buf[pos] = b'a';
            }
            if len >= 2 {
                let units = len / 2;
                for u in [0, units / 2, units - 1] {
                    buf[u * 2] = 0x28;
                    buf[u * 2 + 1] = 0x20;
                    assert_eq!(disp::find_u16_le(&buf, 0x2028, 16, false), Some(u));
                    assert_eq!(disp::find_u16_le(&buf, 0x2028, 16, true), Some(u));
                    assert_eq!(disp::find_u16_line_term_le(&buf, 16, false), Some(u));
                    assert_eq!(disp::find_u16_line_term_le(&buf, 16, true), Some(u));
                    buf[u * 2] = b'a';
                    buf[u * 2 + 1] = b'a';
                }
            }
        }
    }
    eprintln!("[Step 15.2 parity across 0..=260 B (AVX2 + SSE2 + odd UTF-16LE) PASSED]");

    // 2. AVX2 Two-TU vs incumbent AVX2/SSE2 (plus forced-SSE2 baseline guard at 64..65536 B!)
    for &(label, mode, thr, force_sse2) in &[
        ("find_json_special (no-match, AVX2, thr=32)", 0u8, 32usize, false),
        ("find_json_special (mid-match, AVX2, thr=32)", 1u8, 32usize, false),
        ("find_json_special (early@12B, AVX2, thr=32)", 2u8, 32usize, false),
        ("find_byte (no-match, AVX2, thr=32)", 3u8, 32usize, false),
        ("find_byte2 (no-match, AVX2, thr=32)", 4u8, 32usize, false),
        ("find_u16_le (no-match, AVX2, thr=32B)", 5u8, 32usize, false),
        ("find_u16_line_term_le (no-match, AVX2, thr=32B)", 6u8, 32usize, false),
        ("find_byte (no-match, SSE2-baseline vs AVX2, thr=32)", 3u8, 32usize, true),
        ("find_u16_le (no-match, SSE2-baseline vs AVX2, thr=32B)", 5u8, 32usize, true),
    ] {
        eprintln!("\n=== {label} ===");
        eprintln!(
            "{:>7} | {:>10} | {:>10} | {:>8} | {:>9} | {:>13}",
            "len", "Rust (ns)", "Laser (ns)", "Ratio", "Delta", "IQR (R/L)"
        );
        for &len in lens {
            if force_sse2 && len < 64 {
                continue;
            }
            let iters = iters_for(len);
            let mut buf = vec![b'a'; len];
            if mode == 1 && len > 0 {
                buf[len / 2] = b'"';
            } else if mode == 2 && len > 12 {
                buf[12] = b'"';
            }
            let mut two = vec![0u8; len * 2];
            for i in 0..len {
                two[i * 2] = buf[i];
            }
            let (rm, lm, riqr, liqr) = match mode {
                0..=2 => paired_median_iqr(
                    trials,
                    iters,
                    || { black_box(simd::find_json_special(black_box(&buf))); },
                    || { black_box(disp::find_json_special(black_box(&buf), thr, force_sse2)); },
                ),
                3 => paired_median_iqr(
                    trials,
                    iters,
                    || { black_box(simd::find_byte_simd(black_box(&buf), b'Z')); },
                    || { black_box(disp::find_byte(black_box(&buf), b'Z', thr, force_sse2)); },
                ),
                4 => paired_median_iqr(
                    trials,
                    iters,
                    || { black_box(simd::find_byte2_simd(black_box(&buf), b'\n', b'\r')); },
                    || { black_box(disp::find_byte2(black_box(&buf), b'\n', b'\r', thr, force_sse2)); },
                ),
                5 => paired_median_iqr(
                    trials,
                    iters,
                    || { black_box(simd::find_u16_le_bytes_simd(black_box(&two), 0x2028)); },
                    || { black_box(disp::find_u16_le(black_box(&two), 0x2028, thr, force_sse2)); },
                ),
                _ => paired_median_iqr(
                    trials,
                    iters,
                    || { black_box(simd::find_u16_line_term_le_bytes_simd(black_box(&two))); },
                    || { black_box(disp::find_u16_line_term_le(black_box(&two), thr, force_sse2)); },
                ),
            };
            eprintln!(
                "{:>7} | {:>10.2} | {:>10.2} | {:>7.3}x | {:>+8.2}ns | {:>5.2}/{:<5.2}",
                len,
                rm,
                lm,
                lm / rm,
                lm - rm,
                riqr,
                liqr
            );
        }
    }
}

/// Phase 16 Step 16.1: Exhaustive parity (0..=260 chars, every mismatch position, nonzero UTF-16
/// high bytes, unaligned slices, length mismatches, AND parameterized paired-chunk boundary tests!)
/// plus pinned-CPU paired microbenchmarks across `T in {16, 32, 64}` (AVX2 + forced-SSE2 vs
/// incumbent `simd::equal_u8_u16_le_simd`) and end-to-end mixed-width `String` equality (`===` /
/// `startsWith` on Latin-1 vs UTF-16 two-byte strings).
#[test]
fn step_161_equal_u8_u16_le_exhaustive_parity_and_chunk_boundaries() {
    use ibex_vm::laser_vm_simd_dispatch as disp;

    // Length mismatches & empty
    assert!(disp::equal_u8_u16_le(&[], &[], 32, false));
    assert!(disp::equal_u8_u16_le(&[], &[], 32, true));
    assert!(!disp::equal_u8_u16_le(b"a", b"a", 32, false));
    assert!(!disp::equal_u8_u16_le(b"a", b"a\x00\x00", 32, false));
    assert!(!disp::equal_u8_u16_le(b"", b"\x00", 32, false));

    // Exhaustive lengths 0..=260 (specifically covering the Astra 33..47 + 32k & 64k regions!)
    // across all unaligned offsets and every single low-byte & high-byte mismatch position!
    for len in 0..=260usize {
        let mut one_backing = vec![0u8; len + 17];
        let mut two_backing = vec![0u8; len * 2 + 35];
        let a1 = len % 17;
        let a2 = (len * 3) % 35;
        let one = &mut one_backing[a1..a1 + len];
        let two = &mut two_backing[a2..a2 + len * 2];
        for i in 0..len {
            let b = ((i.wrapping_mul(37).wrapping_add(11)) & 0xFF) as u8;
            one[i] = b;
            two[i * 2] = b;
            two[i * 2 + 1] = 0;
        }
        for &thr in &[16usize, 32, 64] {
            assert!(disp::equal_u8_u16_le(one, two, thr, false), "avx2 eq len={len} thr={thr}");
            assert!(disp::equal_u8_u16_le(one, two, thr, true), "sse2 eq len={len} thr={thr}");
        }
        let positions: Vec<usize> = if len <= 100 {
            (0..len).collect()
        } else {
            vec![0, 1, 7, 8, 15, 16, 17, 31, 32, 33, 47, 48, 63, 64, 79, 80, len / 2, len - 17, len - 16, len - 1]
                .into_iter()
                .filter(|&p| p < len)
                .collect()
        };
        for pos in positions {
            two[pos * 2] ^= 1;
            for &thr in &[16usize, 32, 64] {
                assert!(!disp::equal_u8_u16_le(one, two, thr, false), "avx2 lo len={len} pos={pos} thr={thr}");
                assert!(!disp::equal_u8_u16_le(one, two, thr, true), "sse2 lo len={len} pos={pos} thr={thr}");
            }
            two[pos * 2] ^= 1;
            two[pos * 2 + 1] = 1;
            for &thr in &[16usize, 32, 64] {
                assert!(!disp::equal_u8_u16_le(one, two, thr, false), "avx2 hi len={len} pos={pos} thr={thr}");
                assert!(!disp::equal_u8_u16_le(one, two, thr, true), "sse2 hi len={len} pos={pos} thr={thr}");
            }
            two[pos * 2 + 1] = 0;
        }
    }

    // Parameterized paired-chunk boundary verification (exact chunk-1, chunk, chunk+1, last)!
    for &chunk_limit in &[17usize, 32, 64, 97] {
        let len = chunk_limit * 3 + 19;
        let one: Vec<u8> = (0..len).map(|i| (i * 13 + 5) as u8).collect();
        let mut two = vec![0u8; len * 2];
        for i in 0..len {
            two[i * 2] = one[i];
        }
        assert!(disp::equal_u8_u16_le_with_chunk_limit(&one, &two, 16, false, chunk_limit));
        assert!(disp::equal_u8_u16_le_with_chunk_limit(&one, &two, 16, true, chunk_limit));
        for pos in [
            0,
            chunk_limit - 1,
            chunk_limit,
            chunk_limit + 1,
            chunk_limit * 2 - 1,
            chunk_limit * 2,
            len - 1,
        ] {
            two[pos * 2] ^= 0x80;
            assert!(
                !disp::equal_u8_u16_le_with_chunk_limit(&one, &two, 16, false, chunk_limit),
                "chunk avx2 lo limit={chunk_limit} pos={pos}"
            );
            assert!(
                !disp::equal_u8_u16_le_with_chunk_limit(&one, &two, 16, true, chunk_limit),
                "chunk sse2 lo limit={chunk_limit} pos={pos}"
            );
            two[pos * 2] ^= 0x80;

            two[pos * 2 + 1] = 0x04;
            assert!(
                !disp::equal_u8_u16_le_with_chunk_limit(&one, &two, 16, false, chunk_limit),
                "chunk avx2 hi limit={chunk_limit} pos={pos}"
            );
            two[pos * 2 + 1] = 0;
        }
    }
}

#[test]
#[ignore = "Phase 16 Step 16.1 pinned-CPU equal_u8_u16_le micro + e2e spike; run with taskset -c 2 cargo test --release -p ibex-vm --test laser_vm_simd_spike bench_step_161 -- --ignored --nocapture"]
fn bench_step_161_equal_u8_u16_le_avx2_and_sse2_spike() {
    use ibex_compile::{CompileOptions, compile_source};
    use ibex_vm::laser_vm_simd_dispatch as disp;
    use ibex_vm::{Vm, VmConfig};

    let trials = 15usize;
    let lens: &[usize] = &[
        0, 4, 8, 12, 15, 16, 20, 24, 31, 32, 33, 47, 48, 63, 64, 80, 96, 128, 160, 256, 1024, 4096,
        16384, 65536,
    ];
    let iters_for = |len: usize| -> usize {
        if len <= 64 {
            200_000
        } else if len <= 256 {
            100_000
        } else if len <= 1024 {
            50_000
        } else if len <= 16384 {
            10_000
        } else {
            3_000
        }
    };

    eprintln!("\n[Step 16.1 host AVX2 detected = {}]", disp::has_avx2());

    for &(label, diff_mode, thr, force_sse2) in &[
        ("equal_u8_u16_le (all-equal, AVX2, T=128)", 0u8, 128usize, false),
        ("equal_u8_u16_le (all-equal, AVX2, T=256)", 0u8, 256usize, false),
        ("equal_u8_u16_le (mid-diff, AVX2, T=256)", 1u8, 256usize, false),
        ("equal_u8_u16_le (early-diff@12, AVX2, T=256)", 2u8, 256usize, false),
        ("equal_u8_u16_le (all-equal, safe inline as_chunks vs SSE2, T=usize::MAX)", 0u8, usize::MAX, false),
    ] {
        eprintln!("\n=== {label} ===");
        eprintln!(
            "{:>7} | {:>10} | {:>10} | {:>8} | {:>9} | {:>13}",
            "chars", "Rust (ns)", "Laser (ns)", "Ratio", "Delta", "IQR (R/L)"
        );
        for &len in lens {
            let iters = iters_for(len);
            let one: Vec<u8> = (0..len).map(|i| b'a' + (i % 26) as u8).collect();
            let mut two = vec![0u8; len * 2];
            for i in 0..len {
                two[i * 2] = one[i];
            }
            if diff_mode == 1 && len > 0 {
                two[(len / 2) * 2] ^= 1;
            } else if diff_mode == 2 && len > 12 {
                two[12 * 2] ^= 1;
            }
            let (rm, lm, riqr, liqr) = paired_median_iqr(
                trials,
                iters,
                || {
                    black_box(simd::equal_u8_u16_le_simd(black_box(&one), black_box(&two)));
                },
                || {
                    black_box(disp::equal_u8_u16_le(
                        black_box(&one),
                        black_box(&two),
                        thr,
                        force_sse2,
                    ));
                },
            );
            eprintln!(
                "{:>7} | {:>10.2} | {:>10.2} | {:>7.3}x | {:>+8.2}ns | {:>5.2}/{:<5.2}",
                len,
                rm,
                lm,
                lm / rm,
                lm - rm,
                riqr,
                liqr
            );
        }
    }

    // End-to-end mixed-width JS String equality benchmark (`String` slice of UTF-16 string carrying
    // pure ASCII characters compared via `===` and `startsWith` against 1-byte Latin-1 string!).
    let workloads: &[(&str, &str)] = &[
        (
            "mixed_width_str_eq_short_24",
            r#"
            "use strict";
            const one = "abcdefghijklmnopqrstuvwx";
            const two = ("\u2603" + one).slice(1);
            let hits = 0;
            for (let i = 0; i < 400000; i++) {
                if (one === two) hits++;
            }
            globalThis.__out = hits;
            "#,
        ),
        (
            "mixed_width_str_eq_long_4096",
            r#"
            "use strict";
            const one = "abcdefgh".repeat(512);
            const two = ("\u2603" + one).slice(1);
            let hits = 0;
            for (let i = 0; i < 60000; i++) {
                if (one === two) hits++;
            }
            globalThis.__out = hits;
            "#,
        ),
        (
            "mixed_width_starts_with_1024",
            r#"
            "use strict";
            const hay = "\u2603" + "0123456789abcdef".repeat(64) + "tail";
            const needle = "0123456789abcdef".repeat(64);
            let hits = 0;
            for (let i = 0; i < 80000; i++) {
                if (hay.startsWith(needle, 1)) hits++;
            }
            globalThis.__out = hits;
            "#,
        ),
    ];
    eprintln!("\n=== End-to-End Mixed-Width JS String Equality ===");
    for &(name, src) in workloads {
        let ibc = compile_source(
            src,
            &CompileOptions {
                filename: format!("{name}.js"),
                is_typescript: false,
                ..Default::default()
            },
        )
        .expect("compile mixed-width workload");
        let mut times = Vec::new();
        for _ in 0..7 {
            let mut vm = Vm::new(VmConfig::default()).expect("Vm::new");
            let t0 = Instant::now();
            vm.run_module(ibc.clone()).expect("run_module");
            times.push(t0.elapsed().as_secs_f64() * 1000.0);
            black_box(vm.get_global("__out"));
        }
        times.sort_by(|a, b| a.total_cmp(b));
        eprintln!(
            "  [VM e2e {name:34}] median={:.2}ms (all={:?})",
            times[3],
            times.iter().map(|t| format!("{t:.2}")).collect::<Vec<_>>()
        );
    }
}
