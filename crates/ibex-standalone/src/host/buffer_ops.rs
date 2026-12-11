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

#[inline(always)]
fn hex_nibble(b: u8) -> i8 {
    match b {
        b'0'..=b'9' => (b - b'0') as i8,
        b'a'..=b'f' => (b - b'a' + 10) as i8,
        b'A'..=b'F' => (b - b'A' + 10) as i8,
        _ => -1,
    }
}

const B64_DEC_LUT: [i8; 128] = {
    let mut lut = [-1i8; 128];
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

fn encode_hex_bytes(src: &[u8]) -> Vec<u8> {
    let mut out = vec![0u8; src.len() * 2];
    for (i, &b) in src.iter().enumerate() {
        out[i * 2] = HEX_LOWER[(b >> 4) as usize];
        out[i * 2 + 1] = HEX_LOWER[(b & 0x0f) as usize];
    }
    out
}

fn decode_hex_bytes(src: &[u8]) -> Vec<u8> {
    let pairs = src.len() >> 1;
    let mut out = Vec::with_capacity(pairs);
    for i in 0..pairs {
        let hi = hex_nibble(src[i * 2]);
        let lo = hex_nibble(src[i * 2 + 1]);
        if hi < 0 || lo < 0 {
            break;
        }
        out.push(((hi as u8) << 4) | (lo as u8));
    }
    out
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
    let mut i = 0usize;
    while i + 3 <= src.len() {
        let n = ((src[i] as u32) << 16) | ((src[i + 1] as u32) << 8) | (src[i + 2] as u32);
        out.push(table[((n >> 18) & 63) as usize]);
        out.push(table[((n >> 12) & 63) as usize]);
        out.push(table[((n >> 6) & 63) as usize]);
        out.push(table[(n & 63) as usize]);
        i += 3;
    }
    if rem == 1 {
        let n = (src[i] as u32) << 16;
        out.push(table[((n >> 18) & 63) as usize]);
        out.push(table[((n >> 12) & 63) as usize]);
        if !url_safe {
            out.push(b'=');
            out.push(b'=');
        }
    } else if rem == 2 {
        let n = ((src[i] as u32) << 16) | ((src[i + 1] as u32) << 8);
        out.push(table[((n >> 18) & 63) as usize]);
        out.push(table[((n >> 12) & 63) as usize]);
        out.push(table[((n >> 6) & 63) as usize]);
        if !url_safe {
            out.push(b'=');
        }
    }
    out
}

fn decode_b64_bytes(src: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity((src.len() * 3) / 4);
    let mut buf: u32 = 0;
    let mut count: u32 = 0;
    for &c in src {
        if c == b'=' {
            break;
        }
        if c >= 128 {
            continue;
        }
        let v = B64_DEC_LUT[c as usize];
        if v < 0 {
            continue;
        }
        buf = (buf << 6) | (v as u32);
        count += 1;
        if count == 4 {
            out.push(((buf >> 16) & 0xff) as u8);
            out.push(((buf >> 8) & 0xff) as u8);
            out.push((buf & 0xff) as u8);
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

fn byte_length_b64(src: &[u8]) -> usize {
    let mut valid = 0usize;
    for &c in src {
        if c == b'=' {
            break;
        }
        if c < 128 && B64_DEC_LUT[c as usize] >= 0 {
            valid += 1;
        }
    }
    (valid / 4) * 3
        + match valid % 4 {
            2 => 1,
            3 => 2,
            _ => 0,
        }
}

fn byte_length_hex(src: &[u8]) -> usize {
    let pairs = src.len() >> 1;
    for i in 0..pairs {
        if hex_nibble(src[i * 2]) < 0 || hex_nibble(src[i * 2 + 1]) < 0 {
            return i;
        }
    }
    pairs
}

/// Fast byte-subslice search using `memchr` on the first + last byte before full comparison.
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
        return match hay[start..].iter().position(|&b| b == first) {
            Some(rel) => (start + rel) as isize,
            None => -1,
        };
    }
    let last = needle[nlen - 1];
    let last_off = nlen - 1;
    let limit = hay.len() - nlen;
    let mut pos = start;
    while pos <= limit {
        // Fast vectorized-friendly scan for first byte via libc::memchr on slices >= 16 bytes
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
                (Ok(Some(sa)), Ok(Some(sb))) => Some(Ok(sa.cmp(sb))),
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
