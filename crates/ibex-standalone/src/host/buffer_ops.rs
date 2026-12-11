//! Native Rust/SIMD `Buffer` encoding, decoding, comparison, and search host ops (`LLP 0031` Slice 1A).
//!
//! Lives strictly inside `crates/ibex-standalone` (0 bytes in `ibex-vm`/`ibex-cli`/`Exact3`).
//! Uses zero-copy `with_bytes` / `try_borrow_raw_bytes` views so encoding/comparison/search never
//! copy `TypedArray` / `ArrayBuffer` payloads onto the Rust heap.
//!
//! @ref LLP 0031#slice-1a--zero-copy-with_bytes--js-shim-copy-removal--native-buffer--streaming-crypto-b2 — native Buffer ops

use super::{alloc_str_val, alloc_u8_array, throw_io, try_borrow_raw_bytes, with_bytes};
use ibex_value::Value;
use ibex_vm::Vm;
use ibex_vm::coerce::to_string_val;
use ibex_vm::string::{is_all_ascii, string_parts};

pub const OP_BUF_ENCODE_HEX: u16 = 100;
pub const OP_BUF_DECODE_HEX: u16 = 101;
pub const OP_BUF_ENCODE_B64: u16 = 102;
pub const OP_BUF_DECODE_B64: u16 = 103;
pub const OP_BUF_ENCODE_LATIN1: u16 = 104;
pub const OP_BUF_DECODE_LATIN1: u16 = 105;
pub const OP_BUF_ENCODE_UTF16LE: u16 = 106;
pub const OP_BUF_DECODE_UTF16LE: u16 = 107;
pub const OP_BUF_COMPARE: u16 = 108;
pub const OP_BUF_INDEX_OF: u16 = 109;
pub const OP_BUF_IS_ASCII: u16 = 110;
pub const OP_BUF_BYTE_LENGTH: u16 = 111;

const HEX_LOWER: &[u8; 16] = b"0123456789abcdef";
const B64_STD: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
const B64_URL: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";

const HEX_DEC_LUT: [i8; 256] = {
    let mut lut = [-1i8; 256];
    let mut i = 0usize;
    while i < 10 {
        lut[b'0' as usize + i] = i as i8;
        i += 1;
    }
    let mut a = 0usize;
    while a < 6 {
        lut[b'a' as usize + a] = (10 + a) as i8;
        lut[b'A' as usize + a] = (10 + a) as i8;
        a += 1;
    }
    lut
};

const B64_DEC_LUT: [i8; 256] = {
    let mut lut = [-1i8; 256];
    let mut i = 0usize;
    while i < 26 {
        lut[b'A' as usize + i] = i as i8;
        lut[b'a' as usize + i] = (26 + i) as i8;
        i += 1;
    }
    let mut d = 0usize;
    while d < 10 {
        lut[b'0' as usize + d] = (52 + d) as i8;
        d += 1;
    }
    lut[b'+' as usize] = 62;
    lut[b'-' as usize] = 62;
    lut[b'/' as usize] = 63;
    lut[b'_' as usize] = 63;
    lut
};

#[inline(always)]
fn hex_nibble(b: u8) -> i8 {
    HEX_DEC_LUT[b as usize]
}

fn encode_hex_bytes(src: &[u8]) -> Vec<u8> {
    let out_len = src.len() * 2;
    let mut out = Vec::with_capacity(out_len);
    #[allow(clippy::uninit_vec)]
    unsafe {
        out.set_len(out_len);
    }
    let dst = out.as_mut_ptr();
    let mut i = 0usize;
    #[cfg(target_arch = "x86_64")]
    if src.len() >= 32 && std::arch::is_x86_feature_detected!("avx2") {
        // SAFETY: AVX2 runtime-verified above; `out` has `src.len() * 2` writable bytes.
        i = unsafe { encode_hex_avx2(src, dst) };
    }
    #[cfg(target_arch = "x86_64")]
    if src.len() - i >= 16 && std::arch::is_x86_feature_detected!("ssse3") {
        // SAFETY: SSSE3 runtime-verified above; `out` has `src.len() * 2` writable bytes.
        i += unsafe { encode_hex_ssse3(&src[i..], dst.add(i * 2)) };
    }
    while i < src.len() {
        let b = src[i];
        unsafe {
            *dst.add(i * 2) = HEX_LOWER[(b >> 4) as usize];
            *dst.add(i * 2 + 1) = HEX_LOWER[(b & 0x0f) as usize];
        }
        i += 1;
    }
    out
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2")]
unsafe fn encode_hex_avx2(src: &[u8], dst: *mut u8) -> usize {
    use std::arch::x86_64::*;
    let lut128 = unsafe { _mm_loadu_si128(HEX_LOWER.as_ptr() as *const __m128i) };
    let lut = _mm256_broadcastsi128_si256(lut128);
    let mask_lo = _mm256_set1_epi8(0x0f);
    let mut i = 0usize;
    let len = src.len();
    while i + 32 <= len {
        let v = unsafe { _mm256_loadu_si256(src.as_ptr().add(i) as *const __m256i) };
        let hi_nib = _mm256_and_si256(_mm256_srli_epi16(v, 4), mask_lo);
        let lo_nib = _mm256_and_si256(v, mask_lo);
        let hi_asc = _mm256_shuffle_epi8(lut, hi_nib);
        let lo_asc = _mm256_shuffle_epi8(lut, lo_nib);
        let u_lo = _mm256_unpacklo_epi8(hi_asc, lo_asc);
        let u_hi = _mm256_unpackhi_epi8(hi_asc, lo_asc);
        // Reorder 128-bit lanes: [u_lo.lo, u_hi.lo] = bytes 0..15, [u_lo.hi, u_hi.hi] = bytes 16..31.
        let out0 = _mm256_permute2x128_si256(u_lo, u_hi, 0x20);
        let out1 = _mm256_permute2x128_si256(u_lo, u_hi, 0x31);
        unsafe {
            _mm256_storeu_si256(dst.add(i * 2) as *mut __m256i, out0);
            _mm256_storeu_si256(dst.add(i * 2 + 32) as *mut __m256i, out1);
        }
        i += 32;
    }
    i
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "ssse3")]
unsafe fn encode_hex_ssse3(src: &[u8], dst: *mut u8) -> usize {
    use std::arch::x86_64::*;
    let lut = unsafe { _mm_loadu_si128(HEX_LOWER.as_ptr() as *const __m128i) };
    let mask_lo = _mm_set1_epi8(0x0f);
    let mut i = 0usize;
    let len = src.len();
    while i + 16 <= len {
        let v = unsafe { _mm_loadu_si128(src.as_ptr().add(i) as *const __m128i) };
        let hi_nib = _mm_and_si128(_mm_srli_epi16(v, 4), mask_lo);
        let lo_nib = _mm_and_si128(v, mask_lo);
        let hi_asc = _mm_shuffle_epi8(lut, hi_nib);
        let lo_asc = _mm_shuffle_epi8(lut, lo_nib);
        let out_lo = _mm_unpacklo_epi8(hi_asc, lo_asc);
        let out_hi = _mm_unpackhi_epi8(hi_asc, lo_asc);
        unsafe {
            _mm_storeu_si128(dst.add(i * 2) as *mut __m128i, out_lo);
            _mm_storeu_si128(dst.add(i * 2 + 16) as *mut __m128i, out_hi);
        }
        i += 16;
    }
    i
}

fn decode_hex_bytes(src: &[u8]) -> Vec<u8> {
    let pairs = src.len() >> 1;
    let mut out = Vec::with_capacity(pairs);
    let mut i = 0usize;
    #[cfg(target_arch = "x86_64")]
    if pairs >= 16 && std::arch::is_x86_feature_detected!("ssse3") {
        // SAFETY: SSSE3 runtime-verified above.
        #[allow(clippy::uninit_vec)]
        unsafe {
            out.set_len(pairs);
            i = decode_hex_ssse3(src, pairs, out.as_mut_ptr());
            out.set_len(i);
        }
    }
    // Fast 8-pair unrolled LUT decode fallback / tail.
    while i + 8 <= pairs {
        let p = &src[i * 2..i * 2 + 16];
        let mut h = [0i8; 8];
        let mut l = [0i8; 8];
        let mut bad = 0i8;
        for k in 0..8 {
            h[k] = HEX_DEC_LUT[p[k * 2] as usize];
            l[k] = HEX_DEC_LUT[p[k * 2 + 1] as usize];
            bad |= h[k] | l[k];
        }
        if bad < 0 {
            break;
        }
        let mut block = [0u8; 8];
        for k in 0..8 {
            block[k] = ((h[k] as u8) << 4) | (l[k] as u8);
        }
        out.extend_from_slice(&block);
        i += 8;
    }
    while i < pairs {
        let hi = HEX_DEC_LUT[src[i * 2] as usize];
        let lo = HEX_DEC_LUT[src[i * 2 + 1] as usize];
        if hi < 0 || lo < 0 {
            break;
        }
        out.push(((hi as u8) << 4) | (lo as u8));
        i += 1;
    }
    out
}

/// SSSE3 32-hex-char -> 16-byte decoder; bails cleanly to scalar tail on any invalid hex char.
#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "ssse3")]
unsafe fn decode_hex_ssse3(src: &[u8], pairs: usize, dst: *mut u8) -> usize {
    use std::arch::x86_64::*;
    let zero_off = _mm_set1_epi8(b'0' as i8);
    let nine_plus_1 = _mm_set1_epi8(10);
    let lc_mask = _mm_set1_epi8(0x20);
    let a_off = _mm_set1_epi8(b'a' as i8);
    let six = _mm_set1_epi8(6);
    let ten = _mm_set1_epi8(10);
    let mul_pack = _mm_set1_epi16(0x0110);
    let pack_shuf = _mm_setr_epi8(0, 2, 4, 6, 8, 10, 12, 14, -1, -1, -1, -1, -1, -1, -1, -1);
    let mut i = 0usize;
    while i + 16 <= pairs {
        let v0 = unsafe { _mm_loadu_si128(src.as_ptr().add(i * 2) as *const __m128i) };
        let v1 = unsafe { _mm_loadu_si128(src.as_ptr().add(i * 2 + 16) as *const __m128i) };
        // Decode 16 chars -> 16 nibbles + validity check for each vector:
        let mut nibs = [_mm_setzero_si128(); 2];
        for (idx, v) in [v0, v1].iter().enumerate() {
            // Check high bit clear (ASCII < 128)
            let d = _mm_sub_epi8(*v, zero_off);
            let is_dig = _mm_and_si128(
                _mm_cmpgt_epi8(nine_plus_1, d),
                _mm_cmpgt_epi8(d, _mm_set1_epi8(-1)),
            );
            let lc = _mm_or_si128(*v, lc_mask);
            let a = _mm_sub_epi8(lc, a_off);
            let is_hex = _mm_and_si128(
                _mm_cmpgt_epi8(six, a),
                _mm_cmpgt_epi8(a, _mm_set1_epi8(-1)),
            );
            let valid = _mm_or_si128(is_dig, is_hex);
            if _mm_movemask_epi8(valid) != 0xffff {
                return i;
            }
            let a_val = _mm_add_epi8(a, ten);
            let nib = _mm_or_si128(_mm_and_si128(is_dig, d), _mm_and_si128(is_hex, a_val));
            // Combine pairs: byte0 * 16 + byte1 via maddubs_epi16(nib, 0x0110)
            let paired = _mm_maddubs_epi16(nib, mul_pack);
            nibs[idx] = _mm_shuffle_epi8(paired, pack_shuf);
        }
        let combined = _mm_unpacklo_epi64(nibs[0], nibs[1]);
        unsafe {
            _mm_storeu_si128(dst.add(i) as *mut __m128i, combined);
        }
        i += 16;
    }
    i
}

fn encode_b64_bytes(src: &[u8], url_safe: bool) -> Vec<u8> {
    let table = if url_safe { B64_URL } else { B64_STD };
    let full_groups = src.len() / 3;
    let rem = src.len() % 3;
    let out_len = if url_safe {
        full_groups * 4 + if rem == 0 { 0 } else { rem + 1 }
    } else {
        src.len().div_ceil(3) * 4
    };
    let mut out = Vec::with_capacity(out_len);
    #[allow(clippy::uninit_vec)]
    unsafe {
        out.set_len(out_len);
    }
    let dst = out.as_mut_ptr();
    let mut i = 0usize;
    let mut o = 0usize;
    #[cfg(target_arch = "x86_64")]
    if src.len() >= 16 && std::arch::is_x86_feature_detected!("ssse3") {
        // SAFETY: SSSE3 runtime-verified above; `out` has `out_len` writable bytes.
        let (si, so) = unsafe { encode_b64_ssse3(src, dst, url_safe) };
        i = si;
        o = so;
    }
    while i + 3 <= src.len() {
        let n = ((src[i] as u32) << 16) | ((src[i + 1] as u32) << 8) | (src[i + 2] as u32);
        unsafe {
            *dst.add(o) = table[((n >> 18) & 63) as usize];
            *dst.add(o + 1) = table[((n >> 12) & 63) as usize];
            *dst.add(o + 2) = table[((n >> 6) & 63) as usize];
            *dst.add(o + 3) = table[(n & 63) as usize];
        }
        i += 3;
        o += 4;
    }
    if rem == 1 {
        let n = (src[i] as u32) << 16;
        unsafe {
            *dst.add(o) = table[((n >> 18) & 63) as usize];
            *dst.add(o + 1) = table[((n >> 12) & 63) as usize];
            if !url_safe {
                *dst.add(o + 2) = b'=';
                *dst.add(o + 3) = b'=';
            }
        }
    } else if rem == 2 {
        let n = ((src[i] as u32) << 16) | ((src[i + 1] as u32) << 8);
        unsafe {
            *dst.add(o) = table[((n >> 18) & 63) as usize];
            *dst.add(o + 1) = table[((n >> 12) & 63) as usize];
            *dst.add(o + 2) = table[((n >> 6) & 63) as usize];
            if !url_safe {
                *dst.add(o + 3) = b'=';
            }
        }
    }
    out
}

/// Wojciech Muła / Daniel Lemire SSSE3 12-byte -> 16-char Base64 encoder.
#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "ssse3")]
unsafe fn encode_b64_ssse3(src: &[u8], dst: *mut u8, url_safe: bool) -> (usize, usize) {
    use std::arch::x86_64::*;
    // Shuffle 12 input bytes into 4 x 32-bit lanes matching `[b1, b0, b2, b1]` per 3-byte group.
    let shuf = _mm_setr_epi8(1, 0, 2, 1, 4, 3, 5, 4, 7, 6, 8, 7, 10, 9, 11, 10);
    let mask0 = _mm_set1_epi32(0x0fc0_fc00u32 as i32);
    let mul0 = _mm_set1_epi32(0x0400_0040u32 as i32);
    let mask1 = _mm_set1_epi32(0x003f_03f0u32 as i32);
    let mul1 = _mm_set1_epi32(0x0100_0010u32 as i32);
    let sub51 = _mm_set1_epi8(51);
    let cmp26 = _mm_set1_epi8(26);
    let v13 = _mm_set1_epi8(13);
    // Reduced index: 26..51 -> 0 (+71), 52..61 -> 1..10 (-4), 62 -> 11 (-19/-17),
    // 63 -> 12 (-16/+32), 0..25 -> 13 (+65).
    let off_lut = if url_safe {
        _mm_setr_epi8(71, -4, -4, -4, -4, -4, -4, -4, -4, -4, -4, -17, 32, 65, 0, 0)
    } else {
        _mm_setr_epi8(71, -4, -4, -4, -4, -4, -4, -4, -4, -4, -4, -19, -16, 65, 0, 0)
    };
    let mut i = 0usize;
    let mut o = 0usize;
    // Need 16 readable bytes at `src.as_ptr().add(i)` for unaligned 128-bit load.
    while i + 16 <= src.len() {
        let v = unsafe { _mm_loadu_si128(src.as_ptr().add(i) as *const __m128i) };
        let s = _mm_shuffle_epi8(v, shuf);
        let t0 = _mm_and_si128(s, mask0);
        let t1 = _mm_mulhi_epu16(t0, mul0);
        let t2 = _mm_and_si128(s, mask1);
        let t3 = _mm_mullo_epi16(t2, mul1);
        let idx = _mm_or_si128(t1, t3);

        let r0 = _mm_subs_epu8(idx, sub51);
        let less26 = _mm_cmpgt_epi8(cmp26, idx);
        let lut_idx = _mm_add_epi8(r0, _mm_and_si128(less26, v13));
        let ascii = _mm_add_epi8(idx, _mm_shuffle_epi8(off_lut, lut_idx));
        unsafe {
            _mm_storeu_si128(dst.add(o) as *mut __m128i, ascii);
        }
        i += 12;
        o += 16;
    }
    (i, o)
}

fn decode_b64_bytes(src: &[u8]) -> Vec<u8> {
    let cap = (src.len() * 3) / 4 + 4;
    let mut out = Vec::with_capacity(cap);
    let mut i = 0usize;
    #[cfg(target_arch = "x86_64")]
    if src.len() >= 20 && std::arch::is_x86_feature_detected!("ssse3") {
        // SAFETY: SSSE3 runtime-verified above; `out` has `(src.len() * 3) / 4 + 4` writable bytes
        // so the 16-byte store per 12 decoded bytes stays strictly within capacity.
        #[allow(clippy::uninit_vec)]
        unsafe {
            out.set_len(cap);
            let (si, so) = decode_b64_ssse3(src, out.as_mut_ptr());
            out.set_len(so);
            i = si;
        }
    }
    // Fast 4-char quad loop: skips per-byte branch when all 4 chars are valid Base64 (99.9% of inputs).
    while i + 4 <= src.len() {
        let c0 = B64_DEC_LUT[src[i] as usize];
        let c1 = B64_DEC_LUT[src[i + 1] as usize];
        let c2 = B64_DEC_LUT[src[i + 2] as usize];
        let c3 = B64_DEC_LUT[src[i + 3] as usize];
        if (c0 | c1 | c2 | c3) < 0 {
            break;
        }
        let n = ((c0 as u32) << 18) | ((c1 as u32) << 12) | ((c2 as u32) << 6) | (c3 as u32);
        out.extend_from_slice(&[((n >> 16) & 0xff) as u8, ((n >> 8) & 0xff) as u8, (n & 0xff) as u8]);
        i += 4;
    }
    let mut buf: u32 = 0;
    let mut count: u32 = 0;
    for &c in &src[i..] {
        if c == b'=' {
            break;
        }
        let v = B64_DEC_LUT[c as usize];
        if v < 0 {
            continue;
        }
        buf = (buf << 6) | (v as u32);
        count += 1;
        if count == 4 {
            out.extend_from_slice(&[
                ((buf >> 16) & 0xff) as u8,
                ((buf >> 8) & 0xff) as u8,
                (buf & 0xff) as u8,
            ]);
            buf = 0;
            count = 0;
        }
    }
    if count == 2 {
        out.push(((buf >> 4) & 0xff) as u8);
    } else if count == 3 {
        out.push(((buf >> 10) & 0xff) as u8);
        out.push(((buf >> 2) & 0xff) as u8);
    }
    out
}

/// SSSE3 16-char -> 12-byte Base64 decoder (handles both standard `+`/`/` and URL-safe `-`/`_`);
/// falls back cleanly to scalar loop on `=` padding, whitespace, or non-Base64 chars.
#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "ssse3")]
unsafe fn decode_b64_ssse3(src: &[u8], dst: *mut u8) -> (usize, usize) {
    use std::arch::x86_64::*;
    let upper_a = _mm_set1_epi8(b'A' as i8);
    let lower_a = _mm_set1_epi8(b'a' as i8);
    let digit_0 = _mm_set1_epi8(b'0' as i8);
    let v26 = _mm_set1_epi8(26);
    let v10 = _mm_set1_epi8(10);
    let neg1 = _mm_set1_epi8(-1);
    let v26_off = _mm_set1_epi8(26);
    let v52_off = _mm_set1_epi8(52);
    let ch_plus = _mm_set1_epi8(b'+' as i8);
    let ch_dash = _mm_set1_epi8(b'-' as i8);
    let ch_slash = _mm_set1_epi8(b'/' as i8);
    let ch_under = _mm_set1_epi8(b'_' as i8);
    let v62 = _mm_set1_epi8(62);
    let v63 = _mm_set1_epi8(63);
    let mul1 = _mm_set1_epi32(0x0140_0140u32 as i32);
    let mul2 = _mm_set1_epi32(0x0001_1000u32 as i32);
    let pack_shuf = _mm_setr_epi8(2, 1, 0, 6, 5, 4, 10, 9, 8, 14, 13, 12, -1, -1, -1, -1);

    let mut i = 0usize;
    let mut o = 0usize;
    // Stop 4 bytes early so the 16-byte output store never exceeds `cap`.
    while i + 20 <= src.len() {
        let v = unsafe { _mm_loadu_si128(src.as_ptr().add(i) as *const __m128i) };
        let du = _mm_sub_epi8(v, upper_a);
        let is_u = _mm_and_si128(_mm_cmpgt_epi8(v26, du), _mm_cmpgt_epi8(du, neg1));

        let dl = _mm_sub_epi8(v, lower_a);
        let is_l = _mm_and_si128(_mm_cmpgt_epi8(v26, dl), _mm_cmpgt_epi8(dl, neg1));

        let dd = _mm_sub_epi8(v, digit_0);
        let is_d = _mm_and_si128(_mm_cmpgt_epi8(v10, dd), _mm_cmpgt_epi8(dd, neg1));

        let is_62 = _mm_or_si128(_mm_cmpeq_epi8(v, ch_plus), _mm_cmpeq_epi8(v, ch_dash));
        let is_63 = _mm_or_si128(_mm_cmpeq_epi8(v, ch_slash), _mm_cmpeq_epi8(v, ch_under));

        let valid = _mm_or_si128(
            _mm_or_si128(is_u, is_l),
            _mm_or_si128(is_d, _mm_or_si128(is_62, is_63)),
        );
        if _mm_movemask_epi8(valid) != 0xffff {
            break;
        }
        let sextet = _mm_or_si128(
            _mm_or_si128(
                _mm_and_si128(is_u, du),
                _mm_and_si128(is_l, _mm_add_epi8(dl, v26_off)),
            ),
            _mm_or_si128(
                _mm_and_si128(is_d, _mm_add_epi8(dd, v52_off)),
                _mm_or_si128(_mm_and_si128(is_62, v62), _mm_and_si128(is_63, v63)),
            ),
        );
        // Pack 4 x 6-bit sextets -> 3 bytes per 32-bit lane (Muła/Lemire pack).
        let merge_ab_cd = _mm_maddubs_epi16(sextet, mul1);
        let merged = _mm_madd_epi16(merge_ab_cd, mul2);
        let packed = _mm_shuffle_epi8(merged, pack_shuf);
        unsafe {
            _mm_storeu_si128(dst.add(o) as *mut __m128i, packed);
        }
        i += 16;
        o += 12;
    }
    (i, o)
}

fn byte_length_b64(src: &[u8]) -> usize {
    // Fast path for clean canonical Base64 strings (no whitespace/invalid chars inside):
    let mut len = src.len();
    while len > 0 && src[len - 1] == b'=' {
        len -= 1;
    }
    let mut i = 0usize;
    let mut clean = true;
    #[cfg(target_arch = "x86_64")]
    if len >= 16 && std::arch::is_x86_feature_detected!("ssse3") {
        // SAFETY: SSSE3 runtime-verified above.
        i = unsafe { count_valid_b64_ssse3(src, len) };
        if i + 16 <= len {
            clean = false;
        }
    }
    if clean {
        while i + 4 <= len {
            let bad = B64_DEC_LUT[src[i] as usize]
                | B64_DEC_LUT[src[i + 1] as usize]
                | B64_DEC_LUT[src[i + 2] as usize]
                | B64_DEC_LUT[src[i + 3] as usize];
            if bad < 0 {
                clean = false;
                break;
            }
            i += 4;
        }
    }
    if clean {
        while i < len {
            if B64_DEC_LUT[src[i] as usize] < 0 {
                clean = false;
                break;
            }
            i += 1;
        }
    }
    let valid = if clean {
        len
    } else {
        let mut cnt = 0usize;
        for &c in src {
            if c == b'=' {
                break;
            }
            if B64_DEC_LUT[c as usize] >= 0 {
                cnt += 1;
            }
        }
        cnt
    };
    (valid / 4) * 3
        + match valid % 4 {
            2 => 1,
            3 => 2,
            _ => 0,
        }
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "ssse3")]
unsafe fn count_valid_b64_ssse3(src: &[u8], len: usize) -> usize {
    use std::arch::x86_64::*;
    let upper_a = _mm_set1_epi8(b'A' as i8);
    let lower_a = _mm_set1_epi8(b'a' as i8);
    let digit_0 = _mm_set1_epi8(b'0' as i8);
    let v26 = _mm_set1_epi8(26);
    let v10 = _mm_set1_epi8(10);
    let neg1 = _mm_set1_epi8(-1);
    let ch_plus = _mm_set1_epi8(b'+' as i8);
    let ch_dash = _mm_set1_epi8(b'-' as i8);
    let ch_slash = _mm_set1_epi8(b'/' as i8);
    let ch_under = _mm_set1_epi8(b'_' as i8);
    let mut i = 0usize;
    while i + 16 <= len {
        let v = unsafe { _mm_loadu_si128(src.as_ptr().add(i) as *const __m128i) };
        let du = _mm_sub_epi8(v, upper_a);
        let is_u = _mm_and_si128(_mm_cmpgt_epi8(v26, du), _mm_cmpgt_epi8(du, neg1));
        let dl = _mm_sub_epi8(v, lower_a);
        let is_l = _mm_and_si128(_mm_cmpgt_epi8(v26, dl), _mm_cmpgt_epi8(dl, neg1));
        let dd = _mm_sub_epi8(v, digit_0);
        let is_d = _mm_and_si128(_mm_cmpgt_epi8(v10, dd), _mm_cmpgt_epi8(dd, neg1));
        let is_62 = _mm_or_si128(_mm_cmpeq_epi8(v, ch_plus), _mm_cmpeq_epi8(v, ch_dash));
        let is_63 = _mm_or_si128(_mm_cmpeq_epi8(v, ch_slash), _mm_cmpeq_epi8(v, ch_under));
        let valid = _mm_or_si128(
            _mm_or_si128(is_u, is_l),
            _mm_or_si128(is_d, _mm_or_si128(is_62, is_63)),
        );
        if _mm_movemask_epi8(valid) != 0xffff {
            return i;
        }
        i += 16;
    }
    i
}

fn byte_length_hex(src: &[u8]) -> usize {
    let pairs = src.len() >> 1;
    let mut i = 0usize;
    #[cfg(target_arch = "x86_64")]
    if pairs >= 16 && std::arch::is_x86_feature_detected!("ssse3") {
        // SAFETY: SSSE3 runtime-verified above.
        i = unsafe { count_valid_hex_pairs_ssse3(src, pairs) };
    }
    while i < pairs {
        if hex_nibble(src[i * 2]) < 0 || hex_nibble(src[i * 2 + 1]) < 0 {
            return i;
        }
        i += 1;
    }
    pairs
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "ssse3")]
unsafe fn count_valid_hex_pairs_ssse3(src: &[u8], pairs: usize) -> usize {
    use std::arch::x86_64::*;
    let zero_off = _mm_set1_epi8(b'0' as i8);
    let nine_plus_1 = _mm_set1_epi8(10);
    let lc_mask = _mm_set1_epi8(0x20);
    let a_off = _mm_set1_epi8(b'a' as i8);
    let six = _mm_set1_epi8(6);
    let neg1 = _mm_set1_epi8(-1);
    let mut i = 0usize;
    while i + 16 <= pairs {
        for half in 0..2 {
            let v = unsafe { _mm_loadu_si128(src.as_ptr().add(i * 2 + half * 16) as *const __m128i) };
            let d = _mm_sub_epi8(v, zero_off);
            let is_dig = _mm_and_si128(_mm_cmpgt_epi8(nine_plus_1, d), _mm_cmpgt_epi8(d, neg1));
            let a = _mm_sub_epi8(_mm_or_si128(v, lc_mask), a_off);
            let is_hex = _mm_and_si128(_mm_cmpgt_epi8(six, a), _mm_cmpgt_epi8(a, neg1));
            if _mm_movemask_epi8(_mm_or_si128(is_dig, is_hex)) != 0xffff {
                return i;
            }
        }
        i += 16;
    }
    i
}

/// Fast byte-subslice search using `libc::memchr` (SIMD AVX2/SSE2) for both 1-byte and
/// multi-byte needles, verifying last byte before middle slice comparison.
fn find_subslice(hay: &[u8], needle: &[u8], start: usize) -> isize {
    if needle.is_empty() {
        return start.min(hay.len()) as isize;
    }
    if start >= hay.len() || needle.len() > hay.len() - start {
        return -1;
    }
    let first = needle[0];
    let nlen = needle.len();
    if nlen == 1 {
        let p = unsafe {
            libc::memchr(
                hay.as_ptr().add(start) as *const libc::c_void,
                first as libc::c_int,
                hay.len() - start,
            )
        };
        return if p.is_null() {
            -1
        } else {
            ((p as usize) - (hay.as_ptr() as usize)) as isize
        };
    }
    let last = needle[nlen - 1];
    let last_off = nlen - 1;
    let limit = hay.len() - nlen;
    let mut pos = start;
    while pos <= limit {
        let rem = limit - pos + 1;
        let hit = if rem >= 16 {
            let p = unsafe {
                libc::memchr(
                    hay.as_ptr().add(pos) as *const libc::c_void,
                    first as libc::c_int,
                    rem,
                )
            };
            if p.is_null() {
                return -1;
            }
            (p as usize) - (hay.as_ptr() as usize)
        } else {
            match hay[pos..=limit].iter().position(|&b| b == first) {
                Some(rel) => pos + rel,
                None => return -1,
            }
        };
        if hay[hit + last_off] == last && hay[hit + 1..hit + last_off] == needle[1..last_off] {
            return hit as isize;
        }
        pos = hit + 1;
    }
    -1
}

/// Borrow raw bytes of a string cell without allocating when 1-byte Latin-1, else convert via UTF-8.
fn with_str_ascii_or_utf8<R>(vm: &mut Vm, val: Value, f: impl FnOnce(&[u8]) -> R) -> Result<R, Value> {
    if val.is_string()
        && let Some(ptr) = val.as_ptr()
    {
        let (bytes, is_two_byte, _, _) = unsafe { string_parts(&vm.heap, ptr) };
        if !is_two_byte && is_all_ascii(bytes) {
            return Ok(f(bytes));
        }
    }
    let s = to_string_val(vm, val)?;
    Ok(f(s.as_bytes()))
}

pub fn dispatch_buffer(vm: &mut Vm, args: &[Value], op: u16) -> Result<Value, Value> {
    match op {
        OP_BUF_ENCODE_HEX => {
            let v = args.first().copied().unwrap_or(Value::UNDEFINED);
            let out = with_bytes(vm, v, encode_hex_bytes)?;
            vm.alloc_ascii_owned(out)
                .map(Value::from_string)
                .map_err(|_| throw_io(vm, "OOM encoding hex"))
        }
        OP_BUF_DECODE_HEX => {
            let v = args.first().copied().unwrap_or(Value::UNDEFINED);
            let out = with_str_ascii_or_utf8(vm, v, decode_hex_bytes)?;
            alloc_u8_array(vm, out)
        }
        OP_BUF_ENCODE_B64 => {
            let v = args.first().copied().unwrap_or(Value::UNDEFINED);
            let url_safe = args.get(1).and_then(|x| x.as_bool()).unwrap_or(false);
            let out = with_bytes(vm, v, |b| encode_b64_bytes(b, url_safe))?;
            vm.alloc_ascii_owned(out)
                .map(Value::from_string)
                .map_err(|_| throw_io(vm, "OOM encoding base64"))
        }
        OP_BUF_DECODE_B64 => {
            let v = args.first().copied().unwrap_or(Value::UNDEFINED);
            let out = with_str_ascii_or_utf8(vm, v, decode_b64_bytes)?;
            alloc_u8_array(vm, out)
        }
        OP_BUF_ENCODE_LATIN1 => {
            let v = args.first().copied().unwrap_or(Value::UNDEFINED);
            let out = if v.is_string()
                && let Some(ptr) = v.as_ptr()
            {
                let (bytes, is_two_byte, _, _) = unsafe { string_parts(&vm.heap, ptr) };
                if !is_two_byte {
                    bytes.to_vec()
                } else {
                    let units = bytes.len() / 2;
                    let mut buf = Vec::with_capacity(units);
                    for i in 0..units {
                        buf.push(bytes[i * 2]);
                    }
                    buf
                }
            } else {
                let s = to_string_val(vm, v)?;
                s.encode_utf16().map(|u| (u & 0xff) as u8).collect()
            };
            alloc_u8_array(vm, out)
        }
        OP_BUF_DECODE_LATIN1 => {
            let v = args.first().copied().unwrap_or(Value::UNDEFINED);
            let copied = with_bytes(vm, v, |b| b.to_vec())?;
            if is_all_ascii(&copied) {
                vm.alloc_ascii_owned(copied)
                    .map(Value::from_string)
                    .map_err(|_| throw_io(vm, "OOM decoding latin1"))
            } else {
                let s: String = copied.into_iter().map(|b| b as char).collect();
                alloc_str_val(vm, &s)
            }
        }
        OP_BUF_ENCODE_UTF16LE => {
            let v = args.first().copied().unwrap_or(Value::UNDEFINED);
            let out = if v.is_string()
                && let Some(ptr) = v.as_ptr()
            {
                let (bytes, is_two_byte, _, _) = unsafe { string_parts(&vm.heap, ptr) };
                if is_two_byte {
                    bytes.to_vec()
                } else {
                    let mut buf = Vec::with_capacity(bytes.len() * 2);
                    for &b in bytes {
                        buf.push(b);
                        buf.push(0);
                    }
                    buf
                }
            } else {
                let s = to_string_val(vm, v)?;
                let mut buf = Vec::with_capacity(s.len() * 2);
                for u in s.encode_utf16() {
                    buf.extend_from_slice(&u.to_le_bytes());
                }
                buf
            };
            alloc_u8_array(vm, out)
        }
        OP_BUF_DECODE_UTF16LE => {
            let v = args.first().copied().unwrap_or(Value::UNDEFINED);
            let raw = with_bytes(vm, v, |b| b[..(b.len() & !1)].to_vec())?;
            // Preserve exact UTF-16 code units (including unpaired surrogates) for Node Buffer/StringDecoder parity!
            let all_ascii = raw.as_chunks::<2>().0.iter().all(|c| c[1] == 0 && c[0] < 0x80);
            if all_ascii {
                let ascii: Vec<u8> = raw.as_chunks::<2>().0.iter().map(|c| c[0]).collect();
                vm.alloc_ascii_owned(ascii)
                    .map(Value::from_string)
                    .map_err(|_| throw_io(vm, "OOM decoding utf16le"))
            } else {
                vm.alloc_utf16_raw(raw)
                    .map(Value::from_string)
                    .map_err(|_| throw_io(vm, "OOM decoding utf16le"))
            }
        }
        OP_BUF_COMPARE => {
            let a = args.first().copied().unwrap_or(Value::UNDEFINED);
            let b = args.get(1).copied().unwrap_or(Value::UNDEFINED);
            let fast = match (try_borrow_raw_bytes(vm, a), try_borrow_raw_bytes(vm, b)) {
                (Ok(Some(sa)), Ok(Some(sb))) => {
                    let min_len = sa.len().min(sb.len());
                    let c = if min_len > 0 {
                        unsafe {
                            libc::memcmp(
                                sa.as_ptr() as *const libc::c_void,
                                sb.as_ptr() as *const libc::c_void,
                                min_len,
                            )
                        }
                    } else {
                        0
                    };
                    let ord = if c < 0 {
                        std::cmp::Ordering::Less
                    } else if c > 0 {
                        std::cmp::Ordering::Greater
                    } else {
                        sa.len().cmp(&sb.len())
                    };
                    Some(Ok(ord))
                }
                (Err(e), _) | (_, Err(e)) => Some(Err(e)),
                _ => None,
            };
            let ord = match fast {
                Some(Ok(o)) => o,
                Some(Err(e)) => return Err(throw_io(vm, e)),
                None => {
                    let ba = with_bytes(vm, a, |s| s.to_vec())?;
                    with_bytes(vm, b, |sb| ba.as_slice().cmp(sb))?
                }
            };
            let res = match ord {
                std::cmp::Ordering::Less => -1,
                std::cmp::Ordering::Equal => 0,
                std::cmp::Ordering::Greater => 1,
            };
            Ok(Value::from_i32(res))
        }
        OP_BUF_INDEX_OF => {
            let hay_v = args.first().copied().unwrap_or(Value::UNDEFINED);
            let needle_v = args.get(1).copied().unwrap_or(Value::UNDEFINED);
            let raw_off = args.get(2).and_then(|x| x.as_f64()).unwrap_or(0.0);
            let off = if raw_off < 0.0 { 0 } else { raw_off as usize };
            let fast = match (try_borrow_raw_bytes(vm, hay_v), try_borrow_raw_bytes(vm, needle_v)) {
                (Ok(Some(hay)), Ok(Some(needle))) => Some(Ok(find_subslice(hay, needle, off))),
                (Err(e), _) | (_, Err(e)) => Some(Err(e)),
                _ => None,
            };
            let idx = match fast {
                Some(Ok(i)) => i,
                Some(Err(e)) => return Err(throw_io(vm, e)),
                None => {
                    let needle = with_bytes(vm, needle_v, |s| s.to_vec())?;
                    with_bytes(vm, hay_v, |hay| find_subslice(hay, &needle, off))?
                }
            };
            Ok(Value::from_f64(idx as f64))
        }
        OP_BUF_IS_ASCII => {
            let v = args.first().copied().unwrap_or(Value::UNDEFINED);
            let ok = match try_borrow_raw_bytes(vm, v) {
                Ok(Some(b)) => is_all_ascii(b),
                Ok(None) => {
                    return Err(throw_io(
                        vm,
                        "The \"input\" argument must be an instance of ArrayBuffer or ArrayBufferView.",
                    ));
                }
                Err(e) => return Err(throw_io(vm, e)),
            };
            Ok(Value::from_bool(ok))
        }
        OP_BUF_BYTE_LENGTH => {
            let v = args.first().copied().unwrap_or(Value::UNDEFINED);
            let enc = to_string_val(vm, args.get(1).copied().unwrap_or(Value::UNDEFINED))?;
            let n = match enc.as_str() {
                "hex" => with_str_ascii_or_utf8(vm, v, byte_length_hex)?,
                "base64" | "base64url" => with_str_ascii_or_utf8(vm, v, byte_length_b64)?,
                "latin1" | "ascii" => {
                    if v.is_string()
                        && let Some(ptr) = v.as_ptr()
                    {
                        let (bytes, is_two_byte, _, _) = unsafe { string_parts(&vm.heap, ptr) };
                        if is_two_byte { bytes.len() / 2 } else { bytes.len() }
                    } else {
                        to_string_val(vm, v)?.encode_utf16().count()
                    }
                }
                "utf16le" => {
                    if v.is_string()
                        && let Some(ptr) = v.as_ptr()
                    {
                        let (bytes, is_two_byte, _, _) = unsafe { string_parts(&vm.heap, ptr) };
                        if is_two_byte { bytes.len() } else { bytes.len() * 2 }
                    } else {
                        to_string_val(vm, v)?.encode_utf16().count() * 2
                    }
                }
                _ => {
                    // utf8
                    if v.is_string()
                        && let Some(ptr) = v.as_ptr()
                    {
                        let (bytes, is_two_byte, _, _) = unsafe { string_parts(&vm.heap, ptr) };
                        if !is_two_byte && is_all_ascii(bytes) {
                            bytes.len()
                        } else if !is_two_byte {
                            // Latin-1: bytes < 0x80 are 1 UTF-8 byte, >= 0x80 are 2 UTF-8 bytes.
                            let non_ascii = bytes.iter().filter(|&&b| b >= 0x80).count();
                            bytes.len() + non_ascii
                        } else {
                            to_string_val(vm, v)?.len()
                        }
                    } else {
                        to_string_val(vm, v)?.len()
                    }
                }
            };
            Ok(Value::from_f64(n as f64))
        }
        _ => Ok(Value::UNDEFINED),
    }
}
