//! Vector scans for regular expressions and substring search: find a byte class or a literal.
//! @ref LLP 0003#2 — these only skip positions that cost no steps, so charges do not change.

/// A set of ASCII bytes as two words, as `FirstByteMask` and `first_ascii_mask` store it.
pub(crate) type AsciiMask = [u64; 2];

#[inline(always)]
fn has(mask: &AsciiMask, other: bool, unit: u16) -> bool {
    if unit < 128 { mask[(unit >> 6) as usize] >> (unit & 63) & 1 != 0 } else { other }
}

/// A set of one-byte characters, a bit for each of the 256 values.
pub(crate) type ByteSet = [u64; 4];

/// How many bytes at the start of `bytes` are in `set`.
#[inline]
pub(crate) fn run_length(bytes: &[u8], set: &ByteSet) -> usize {
    let done = match run_blocks(bytes, set) {
        Err(end) => return end,
        Ok(done) => done,
    };
    let inside = |b: u8| set[usize::from(b >> 6)] >> (b & 63) & 1 != 0;
    done + bytes[done..].iter().position(|&b| !inside(b)).unwrap_or(bytes.len() - done)
}

/// The first position from `from` whose byte is in `mask`, or is not ASCII if `other` is set.
#[inline]
pub(crate) fn find_class(bytes: &[u8], from: usize, mask: &AsciiMask, other: bool) -> Option<usize> {
    // Dense classes such as `\w` usually hit at once.
    if has(mask, other, u16::from(*bytes.get(from)?)) {
        return Some(from);
    }
    let from = from + 1;
    let done = class_blocks(&bytes[from..], mask, other);
    if let Err(hit) = done {
        return Some(from + hit);
    }
    let rest = from + done.unwrap_or(0);
    bytes[rest..].iter().position(|&b| has(mask, other, u16::from(b))).map(|i| rest + i)
}

/// [`find_class`] over little-endian UTF-16. Every unit past ASCII counts as a hit.
#[inline]
pub(crate) fn find_class_utf16(bytes: &[u8], from: usize, mask: &AsciiMask) -> Option<usize> {
    let units = &bytes.as_chunks::<2>().0;
    if has(mask, true, u16::from_le_bytes(*units.get(from)?)) {
        return Some(from);
    }
    let from = from + 1;
    let done = class_blocks_utf16(&units[from..], mask);
    if let Err(hit) = done {
        return Some(from + hit);
    }
    let rest = from + done.unwrap_or(0);
    units[rest..].iter().position(|&u| has(mask, true, u16::from_le_bytes(u))).map(|i| rest + i)
}

/// Compare the first and last byte of `needle` (two bytes or more) with 16 positions at once.
/// `Err` holds a match, `Ok` the first position not yet examined.
#[inline]
pub(crate) fn find_literal(hay: &[u8], needle: &[u8]) -> Result<usize, usize> {
    let gap = needle.len() - 1;
    let (first, last) = (needle[0], needle[gap]);
    let mut at = 0;
    while at + gap + 16 <= hay.len() {
        let mut hits = pair_mask(&hay[at..], gap, first, last);
        while hits != 0 {
            let hit = at + (hits.trailing_zeros() / LANE_BITS) as usize;
            if hay[hit..hit + gap] == needle[..gap] {
                return Err(hit);
            }
            hits &= hits - 1;
        }
        at += 16;
    }
    Ok(at)
}

/// Without a vector version the caller's plain loop does all the work.
#[cfg(not(target_arch = "aarch64"))]
#[inline(always)]
fn run_blocks(_: &[u8], _: &ByteSet) -> Result<usize, usize> {
    Ok(0)
}

#[cfg(target_arch = "aarch64")]
use arm::*;
#[cfg(target_arch = "x86_64")]
use x86::*;
#[cfg(not(any(target_arch = "aarch64", target_arch = "x86_64")))]
use scalar::*;

#[cfg(target_arch = "aarch64")]
mod arm {
    use super::{AsciiMask, ByteSet};
    use core::arch::aarch64::*;

    pub(super) const LANE_BITS: u32 = 4;

    /// One set bit for each lane which is all ones, four bits apart.
    #[inline(always)]
    unsafe fn lanes(v: uint8x16_t) -> u64 {
        unsafe {
            let narrow = vshrn_n_u16::<4>(vreinterpretq_u16_u8(v));
            vget_lane_u64::<0>(vreinterpret_u64_u8(narrow)) & 0x1111_1111_1111_1111
        }
    }

    #[inline(always)]
    pub(super) fn pair_mask(hay: &[u8], gap: usize, first: u8, last: u8) -> u64 {
        assert!(hay.len() >= gap + 16);
        // SAFETY: both loads read 16 bytes inside `hay`.
        unsafe {
            let a = vceqq_u8(vld1q_u8(hay.as_ptr()), vdupq_n_u8(first));
            let b = vceqq_u8(vld1q_u8(hay.as_ptr().add(gap)), vdupq_n_u8(last));
            lanes(vandq_u8(a, b))
        }
    }

    /// The mask is a table of 16 bytes: the upper bits of a character select a byte, and the
    /// lower three a bit. Table lookups past the end give zero, so only `other` admits the rest.
    #[inline(always)]
    unsafe fn class(v: uint8x16_t, table: uint8x16_t, bits: uint8x16_t, other: uint8x16_t) -> u64 {
        unsafe {
            let row = vqtbl1q_u8(table, vshrq_n_u8::<3>(v));
            let bit = vqtbl1q_u8(bits, vandq_u8(v, vdupq_n_u8(7)));
            lanes(vorrq_u8(vtstq_u8(row, bit), vandq_u8(vcgeq_u8(v, vdupq_n_u8(128)), other)))
        }
    }

    const BITS: [u8; 16] = [1, 2, 4, 8, 16, 32, 64, 128, 0, 0, 0, 0, 0, 0, 0, 0];

    #[inline(always)]
    unsafe fn tables(mask: &AsciiMask) -> (uint8x16_t, uint8x16_t) {
        unsafe { (vreinterpretq_u8_u64(vld1q_u64(mask.as_ptr())), vld1q_u8(BITS.as_ptr())) }
    }

    pub(super) fn class_blocks(bytes: &[u8], mask: &AsciiMask, other: bool) -> Result<usize, usize> {
        let blocks = bytes.as_chunks::<16>().0;
        // SAFETY: each load reads one block of 16 bytes.
        unsafe {
            let (table, bits) = tables(mask);
            let other = vdupq_n_u8(if other { 255 } else { 0 });
            for (i, block) in blocks.iter().enumerate() {
                let hits = class(vld1q_u8(block.as_ptr()), table, bits, other);
                if hits != 0 {
                    return Err(i * 16 + (hits.trailing_zeros() / 4) as usize);
                }
            }
        }
        Ok(blocks.len() * 16)
    }

    /// `Err` holds the first byte outside `set`, `Ok` the first position not yet examined. The
    /// upper five bits of a byte select one of the 32 bytes of the set, so no value is special.
    #[inline(always)]
    pub(super) fn run_blocks(bytes: &[u8], set: &ByteSet) -> Result<usize, usize> {
        let blocks = bytes.as_chunks::<16>().0;
        // SAFETY: the set has 32 bytes, and each load reads one block of 16 bytes.
        unsafe {
            let low = vreinterpretq_u8_u64(vld1q_u64(set.as_ptr()));
            let high = vreinterpretq_u8_u64(vld1q_u64(set.as_ptr().add(2)));
            let bits = vld1q_u8(BITS.as_ptr());
            for (i, block) in blocks.iter().enumerate() {
                let v = vld1q_u8(block.as_ptr());
                let row = vqtbl2q_u8(uint8x16x2_t(low, high), vshrq_n_u8::<3>(v));
                let bit = vqtbl1q_u8(bits, vandq_u8(v, vdupq_n_u8(7)));
                let outside = lanes(vceqzq_u8(vandq_u8(row, bit)));
                if outside != 0 {
                    return Err(i * 16 + (outside.trailing_zeros() / LANE_BITS) as usize);
                }
            }
        }
        Ok(blocks.len() * 16)
    }

    pub(super) fn class_blocks_utf16(units: &[[u8; 2]], mask: &AsciiMask) -> Result<usize, usize> {
        let blocks = units.as_chunks::<16>().0;
        // SAFETY: each load reads half of a block of 32 bytes.
        unsafe {
            let (table, bits) = tables(mask);
            let other = vdupq_n_u8(255);
            for (i, block) in blocks.iter().enumerate() {
                let p = block.as_ptr().cast::<u8>();
                let (lo, hi) = (vreinterpretq_u16_u8(vld1q_u8(p)), vreinterpretq_u16_u8(vld1q_u8(p.add(16))));
                // Units past 255 become 255, which is not ASCII either.
                let hits = class(vcombine_u8(vqmovn_u16(lo), vqmovn_u16(hi)), table, bits, other);
                if hits != 0 {
                    return Err(i * 16 + (hits.trailing_zeros() / 4) as usize);
                }
            }
        }
        Ok(blocks.len() * 16)
    }
}

#[cfg(target_arch = "x86_64")]
mod x86 {
    use super::AsciiMask;
    use core::arch::x86_64::*;

    pub(super) const LANE_BITS: u32 = 1;

    #[inline(always)]
    pub(super) fn pair_mask(hay: &[u8], gap: usize, first: u8, last: u8) -> u64 {
        assert!(hay.len() >= gap + 16);
        // SAFETY: SSE2 is part of x86-64, and both loads read 16 bytes inside `hay`.
        unsafe {
            let a = _mm_cmpeq_epi8(_mm_loadu_si128(hay.as_ptr().cast()), _mm_set1_epi8(first as i8));
            let b = _mm_cmpeq_epi8(_mm_loadu_si128(hay.as_ptr().add(gap).cast()), _mm_set1_epi8(last as i8));
            u64::from(_mm_movemask_epi8(_mm_and_si128(a, b)) as u32)
        }
    }

    /// See the Arm version. This lookup ignores bits 4 to 6 of an index, so remove the hits of
    /// bytes that are not ASCII before `other` admits them.
    #[inline]
    #[target_feature(enable = "ssse3")]
    unsafe fn class(v: __m128i, table: __m128i, other: bool) -> u32 {
        let bits = _mm_setr_epi8(1, 2, 4, 8, 16, 32, 64, -128, 0, 0, 0, 0, 0, 0, 0, 0);
        let row = _mm_shuffle_epi8(table, _mm_and_si128(_mm_srli_epi16::<3>(v), _mm_set1_epi8(15)));
        let bit = _mm_shuffle_epi8(bits, _mm_and_si128(v, _mm_set1_epi8(7)));
        let miss = _mm_cmpeq_epi8(_mm_and_si128(row, bit), _mm_setzero_si128());
        let wide = _mm_movemask_epi8(v) as u32;
        let hits = !(_mm_movemask_epi8(miss) as u32) & 0xffff & !wide;
        if other { hits | wide } else { hits }
    }

    #[target_feature(enable = "ssse3")]
    unsafe fn blocks(bytes: &[u8], mask: &AsciiMask, other: bool) -> Result<usize, usize> {
        let blocks = bytes.as_chunks::<16>().0;
        // SAFETY: each load reads one block of 16 bytes.
        unsafe {
            let table = _mm_loadu_si128(mask.as_ptr().cast());
            for (i, block) in blocks.iter().enumerate() {
                let hits = class(_mm_loadu_si128(block.as_ptr().cast()), table, other);
                if hits != 0 {
                    return Err(i * 16 + hits.trailing_zeros() as usize);
                }
            }
        }
        Ok(blocks.len() * 16)
    }

    pub(super) fn class_blocks(bytes: &[u8], mask: &AsciiMask, other: bool) -> Result<usize, usize> {
        if bytes.len() < 16 || !std::arch::is_x86_feature_detected!("ssse3") {
            return Ok(0);
        }
        // SAFETY: the processor has SSSE3.
        unsafe { blocks(bytes, mask, other) }
    }

    pub(super) fn class_blocks_utf16(_: &[[u8; 2]], _: &AsciiMask) -> Result<usize, usize> {
        Ok(0)
    }
}

#[cfg(not(any(target_arch = "aarch64", target_arch = "x86_64")))]
mod scalar {
    use super::AsciiMask;

    pub(super) const LANE_BITS: u32 = 1;

    pub(super) fn pair_mask(hay: &[u8], gap: usize, first: u8, last: u8) -> u64 {
        (0..16).fold(0, |m, i| m | u64::from(hay[i] == first && hay[i + gap] == last) << i)
    }

    pub(super) fn class_blocks(_: &[u8], _: &AsciiMask, _: bool) -> Result<usize, usize> {
        Ok(0)
    }

    pub(super) fn class_blocks_utf16(_: &[[u8; 2]], _: &AsciiMask) -> Result<usize, usize> {
        Ok(0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn random(seed: &mut u64) -> usize {
        *seed ^= *seed << 13;
        *seed ^= *seed >> 7;
        *seed ^= *seed << 17;
        (*seed >> 11) as usize
    }

    #[test]
    fn class_scans_agree_with_a_plain_loop() {
        let mut seed = 0x9e37_79b9_7f4a_7c15;
        for round in 0..20_000 {
            let len = random(&mut seed) % 90;
            // Sparse and dense sets, over all bytes or mostly ASCII ones.
            let mut mask = [random(&mut seed) as u64, (random(&mut seed) as u64) << 11];
            for _ in 0..round % 5 {
                mask[0] &= random(&mut seed) as u64;
                mask[1] &= random(&mut seed) as u64;
            }
            let units: Vec<u16> = (0..len)
                .map(|_| (random(&mut seed) % [128, 256, 0x1_0000][round % 3]) as u16)
                .collect();
            let bytes: Vec<u8> = units.iter().map(|&u| u as u8).collect();
            let wide: Vec<u8> = units.iter().flat_map(|u| u.to_le_bytes()).collect();
            let from = random(&mut seed) % (len + 2);
            for other in [false, true] {
                let want = (from..len).find(|&i| has(&mask, other, u16::from(bytes[i])));
                assert_eq!(find_class(&bytes, from, &mask, other), want);
            }
            let want = (from..len).find(|&i| has(&mask, true, units[i]));
            assert_eq!(find_class_utf16(&wide, from, &mask), want);
        }
    }

    #[test]
    fn every_byte_is_classified_in_every_lane() {
        for byte in 0..=255u8 {
            for lane in 0..34 {
                let mut text = [b'-'; 40];
                text[lane] = byte;
                let mask = if byte < 64 { [1 << byte, 0] } else { [0, 1u64.checked_shl(u32::from(byte) - 64).unwrap_or(0)] };
                let first = if byte == b'-' { 0 } else { lane };
                assert_eq!(find_class(&text, 0, &mask, true), Some(first));
                assert_eq!(find_class(&text, 0, &mask, false), (byte < 128).then_some(first));
            }
        }
    }

    #[test]
    fn runs_end_at_the_first_byte_outside_the_set() {
        // One byte left out of a full set, in every lane of two blocks and of the rest.
        for byte in 0..=255u8 {
            let mut set = [u64::MAX; 4];
            set[usize::from(byte >> 6)] &= !(1 << (byte & 63));
            for lane in 0..40 {
                let mut text = [byte.wrapping_add(1); 40];
                text[lane] = byte;
                assert_eq!(run_length(&text, &set), lane);
                assert_eq!(run_length(&text[..lane], &set), lane);
            }
        }
        let mut seed = 0x6a09_e667_f3bc_c909;
        for _ in 0..20_000 {
            let len = random(&mut seed) % 70;
            let bytes: Vec<u8> = (0..len).map(|_| random(&mut seed) as u8).collect();
            let set: ByteSet = std::array::from_fn(|_| random(&mut seed) as u64 | (random(&mut seed) as u64) << 11);
            let inside = |b: &u8| set[usize::from(b >> 6)] >> (b & 63) & 1 != 0;
            assert_eq!(run_length(&bytes, &set), bytes.iter().take_while(|b| inside(b)).count());
        }
    }

    #[test]
    fn literal_search_agrees_with_windows() {
        let mut seed = 0x2545_f491_4f6c_dd1d;
        for _ in 0..40_000 {
            let len = random(&mut seed) % 120;
            let hay: Vec<u8> = (0..len).map(|_| b'a' + (random(&mut seed) % 3) as u8).collect();
            let size = 1 + random(&mut seed) % 20;
            let needle: Vec<u8> = if size < len && random(&mut seed).is_multiple_of(2) {
                let at = random(&mut seed) % (len - size);
                hay[at..at + size].to_vec()
            } else {
                (0..size).map(|_| b'a' + (random(&mut seed) % 3) as u8).collect()
            };
            let from = random(&mut seed) % (len + 1);
            let want = hay[from..].windows(size).position(|w| w == needle).map(|i| from + i);
            assert_eq!(crate::string::find_bytes_index_of(&hay, &needle, from), want);
        }
    }
}
