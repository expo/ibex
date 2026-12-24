//! 1-byte string allocation helpers with explicit `FLAG_STR_ASCII` stamping and
//! raw-byte UTF-8 string export (`Vm::write_heap_string_utf8_bytes`).

use crate::string::{
    alloc_external_string_cell, alloc_utf16_raw_bytes, fnv1a_bytes, is_all_ascii, string_parts,
};
use crate::vm::Vm;
use ibex_heap::{
    CellHeader, CellKind, FLAG_STR_ASCII, Heap, LARGE_PAYLOAD_THRESHOLD, OutOfMemory, RootVisitor,
    StringInlineCell, string_inline_size,
};
use ibex_value::HeapPtr32;

/// Allocate a 1-byte string on the heap with explicit header flags (`0` or `FLAG_STR_ASCII`).
///
/// # Safety
/// If `FLAG_STR_ASCII` is set in `flags`, every byte in `bytes` must be pure 7-bit ASCII (`< 0x80`).
pub(crate) unsafe fn alloc_1byte_string_with_flags(
    heap: &mut Heap,
    bytes: &[u8],
    flags: u32,
    roots: &mut dyn RootVisitor,
) -> Result<HeapPtr32, OutOfMemory> {
    debug_assert!((flags & !FLAG_STR_ASCII) == 0);
    debug_assert!((flags & FLAG_STR_ASCII) == 0 || is_all_ascii(bytes));
    let len = bytes.len();
    let hash = if len <= 128 { fnv1a_bytes(bytes) } else { 0 };
    if len <= LARGE_PAYLOAD_THRESHOLD.saturating_sub(32) {
        let sz = string_inline_size(len);
        let ptr = heap.alloc_gc(sz, roots)?;
        unsafe {
            let raw = heap.ptr_to_raw(ptr);
            let cell = raw as *mut StringInlineCell;
            (*cell).header = CellHeader::new(CellKind::StringInline, flags, 0, len as u32);
            (*cell).hash = hash;
            (*cell).byte_len = len as u32;
            core::ptr::copy_nonoverlapping(
                bytes.as_ptr(),
                raw.add(core::mem::size_of::<StringInlineCell>()),
                len,
            );
        }
        Ok(ptr)
    } else {
        alloc_external_string_cell(
            heap,
            bytes.to_vec().into_boxed_slice(),
            flags,
            len,
            len,
            hash,
            roots,
        )
    }
}

/// Allocate an owned 1-byte string on the heap with pre-verified flags (`0` or `FLAG_STR_ASCII`),
/// avoiding a rescan when the caller already knows whether all bytes are `< 0x80`.
///
/// # Safety
/// If `FLAG_STR_ASCII` is set in `flags`, every byte in `bytes` must be pure 7-bit ASCII (`< 0x80`).
pub(crate) unsafe fn alloc_1byte_owned_with_flags_heap(
    heap: &mut Heap,
    bytes: Vec<u8>,
    flags: u32,
    roots: &mut dyn RootVisitor,
) -> Result<HeapPtr32, OutOfMemory> {
    debug_assert!((flags & !FLAG_STR_ASCII) == 0);
    debug_assert!((flags & FLAG_STR_ASCII) == 0 || is_all_ascii(&bytes));
    let len = bytes.len();
    if len <= LARGE_PAYLOAD_THRESHOLD.saturating_sub(32) {
        return unsafe { alloc_1byte_string_with_flags(heap, &bytes, flags, roots) };
    }
    alloc_external_string_cell(heap, bytes.into_boxed_slice(), flags, len, len, 0, roots)
}

/// Allocate a 1-byte ASCII/Latin-1 string taking ownership of `bytes` (zero-copy for external strings >16 KiB!).
pub fn alloc_ascii_owned(
    heap: &mut Heap,
    bytes: Vec<u8>,
    roots: &mut dyn RootVisitor,
) -> Result<HeapPtr32, OutOfMemory> {
    let flags = if is_all_ascii(&bytes) {
        FLAG_STR_ASCII
    } else {
        0
    };
    // SAFETY: `FLAG_STR_ASCII` is set only when the scan above found no byte `>= 0x80`.
    unsafe { alloc_1byte_owned_with_flags_heap(heap, bytes, flags, roots) }
}

/// Allocate a 1-byte ASCII/Latin-1 string on the heap (inline if <= 16 KiB, external if > 16 KiB).
pub fn alloc_ascii_string(
    heap: &mut Heap,
    bytes: &[u8],
    roots: &mut dyn RootVisitor,
) -> Result<HeapPtr32, OutOfMemory> {
    let flags = if is_all_ascii(bytes) {
        FLAG_STR_ASCII
    } else {
        0
    };
    unsafe { alloc_1byte_string_with_flags(heap, bytes, flags, roots) }
}

/// Allocate a Rust `&str` as either 1-byte ASCII or 2-byte UTF-16 string on the heap.
pub fn alloc_rust_string(
    heap: &mut Heap,
    s: &str,
    roots: &mut dyn RootVisitor,
) -> Result<HeapPtr32, OutOfMemory> {
    if is_all_ascii(s.as_bytes()) {
        return unsafe { alloc_1byte_string_with_flags(heap, s.as_bytes(), FLAG_STR_ASCII, roots) };
    }
    // Count surrogate pairs as two units to avoid resizing when boxing the payload.
    let units = s.chars().count() + s.bytes().filter(|&b| b >= 0xf0).count();
    let mut bytes = Vec::with_capacity(units * 2);
    for unit in s.encode_utf16() {
        bytes.extend_from_slice(&unit.to_le_bytes());
    }
    alloc_utf16_raw_bytes(heap, bytes, roots)
}

impl Vm {
    /// Nursery-first 1-byte string allocation with explicit header flags (`0` or `FLAG_STR_ASCII`).
    ///
    /// # Safety
    /// If `FLAG_STR_ASCII` is set in `flags`, every byte in `bytes` must be pure 7-bit ASCII (`< 0x80`).
    #[inline]
    pub(crate) unsafe fn alloc_1byte_fast(
        &mut self,
        bytes: &[u8],
        flags: u32,
    ) -> Result<HeapPtr32, OutOfMemory> {
        debug_assert!((flags & !FLAG_STR_ASCII) == 0);
        debug_assert!((flags & FLAG_STR_ASCII) == 0 || is_all_ascii(bytes));
        let len = bytes.len();
        if self.can_nursery_bump()
            && len <= LARGE_PAYLOAD_THRESHOLD.saturating_sub(32)
        {
            let sz = string_inline_size(len) as u32;
            let next = self.state.nursery_ptr.wrapping_add(sz);
            if next <= self.state.nursery_end {
                let off = self.state.nursery_ptr;
                self.state.nursery_ptr = next;
                self.heap.nursery_ptr = next;
                let ptr = HeapPtr32::new(off);
                unsafe {
                    let raw = self.state.cage_base.add(off as usize);
                    let cell = raw as *mut StringInlineCell;
                    (*cell).header = CellHeader::new(CellKind::StringInline, flags, 0, len as u32);
                    (*cell).hash = 0;
                    (*cell).byte_len = len as u32;
                    core::ptr::copy_nonoverlapping(
                        bytes.as_ptr(),
                        raw.add(core::mem::size_of::<StringInlineCell>()),
                        len,
                    );
                }
                return Ok(ptr);
            }
        }
        self.sync_heap_from_state();
        let (prev_minor, prev_major) = (self.heap.minor_gcs, self.heap.major_gcs);
        let ptr = unsafe {
            alloc_1byte_string_with_flags(&mut self.heap, bytes, flags, &mut self.roots)
        }
        .inspect_err(|_| self.state.nursery_ptr = self.heap.nursery_ptr)?;
        self.after_gc_caches(prev_minor, prev_major);
        self.sync_state_from_heap();
        Ok(ptr)
    }

    /// Owned 1-byte string allocation with caller-verified flags (`0` or `FLAG_STR_ASCII`).
    ///
    /// # Safety
    /// If `FLAG_STR_ASCII` is set in `flags`, every byte in `bytes` must be pure 7-bit ASCII (`< 0x80`).
    #[inline]
    pub(crate) unsafe fn alloc_1byte_owned_with_flags(
        &mut self,
        bytes: Vec<u8>,
        flags: u32,
    ) -> Result<HeapPtr32, OutOfMemory> {
        if bytes.len() <= LARGE_PAYLOAD_THRESHOLD.saturating_sub(32) {
            return unsafe { self.alloc_1byte_fast(&bytes, flags) };
        }
        self.sync_heap_from_state();
        let (prev_minor, prev_major) = (self.heap.minor_gcs, self.heap.major_gcs);
        let ptr = unsafe {
            alloc_1byte_owned_with_flags_heap(&mut self.heap, bytes, flags, &mut self.roots)
        }
        .inspect_err(|_| self.state.nursery_ptr = self.heap.nursery_ptr)?;
        self.after_gc_caches(prev_minor, prev_major);
        self.sync_state_from_heap();
        Ok(ptr)
    }

    /// Take ownership of text the caller has already checked, without scanning it again.
    ///
    /// # Safety
    /// Every byte in `bytes` must be pure 7-bit ASCII (`< 0x80`), as for
    /// [`Self::alloc_pure_ascii_fast`].
    pub unsafe fn alloc_pure_ascii_owned(
        &mut self,
        bytes: Vec<u8>,
    ) -> Result<HeapPtr32, OutOfMemory> {
        unsafe { self.alloc_1byte_owned_with_flags(bytes, FLAG_STR_ASCII) }
    }

    /// Copy `range` (in units) of the UTF-16 string `src`. Short text that fits
    /// one byte per unit is stored that way, like most words of a page that has
    /// a few wide characters.
    pub(crate) fn alloc_wide_slice(
        &mut self,
        src: HeapPtr32,
        range: core::ops::Range<usize>,
    ) -> Result<HeapPtr32, OutOfMemory> {
        // SAFETY: a live string. The bytes are copied before anything allocates.
        let (raw, wide, _, _) = unsafe { string_parts(&self.heap, src) };
        debug_assert!(wide);
        let raw = &raw[range.start * 2..range.end * 2];
        let units = raw.as_chunks::<2>().0;
        let mut bytes = [0u8; 128];
        if let Some(bytes) = bytes.get_mut(..units.len()) {
            let mut high = 0;
            for (byte, unit) in bytes.iter_mut().zip(units) {
                *byte = unit[0];
                high |= unit[1];
            }
            if high == 0 {
                return match bytes {
                    [byte @ 0..128] => self.get_ascii_char_str(*byte),
                    bytes => self.alloc_ascii_fast(bytes),
                };
            }
        }
        let raw = raw.to_vec();
        self.alloc_utf16_raw(raw)
    }

    /// Append the UTF-8 byte representation of a heap string cell into `out`.
    ///
    /// When `FLAG_STR_ASCII` is set on a 1-byte `StringInline` or `StringExternal` cell, copies
    /// the raw 1-byte payload directly without scanning for high bytes (`>= 0x80`). Unpaired
    /// UTF-16 surrogates are encoded as U+FFFD, matching `heap_string_to_rust`.
    ///
    /// Writes raw `u8` bytes into `Vec<u8>` without constructing a Rust `&str`/`String` via
    /// `from_utf8_unchecked`, so an in-cage bit flip cannot cause Rust UB.
    ///
    /// @ref LLP 0007.002#23-containment-utf-8-and-coercion-soundness -- raw-byte UTF-8 sink permitted to use FLAG_STR_ASCII hint
    ///
    /// # Safety
    /// `ptr` must point to a valid `StringInline`, `StringExternal`, or `StringSlice` cell inside
    /// `self.heap`.
    #[inline]
    pub unsafe fn write_heap_string_utf8_bytes(&self, ptr: HeapPtr32, out: &mut Vec<u8>) {
        let hdr = unsafe { *(self.heap.ptr_to_raw(ptr) as *const CellHeader) };
        let (raw, is_two_byte, _, _) = unsafe { string_parts(&self.heap, ptr) };
        if !is_two_byte {
            let trusted_ascii = (hdr.flags() & FLAG_STR_ASCII) != 0
                && matches!(
                    hdr.kind(),
                    Some(CellKind::StringInline | CellKind::StringExternal)
                );
            if trusted_ascii || is_all_ascii(raw) {
                out.extend_from_slice(raw);
                return;
            }
            write_latin1_to_utf8(raw, out);
            return;
        }
        write_utf16_to_utf8(raw, out);
    }
}

#[inline(never)]
fn write_latin1_to_utf8(raw: &[u8], out: &mut Vec<u8>) {
    let mut non_ascii = 0usize;
    let (u64_chunks, tail) = raw.as_chunks::<8>();
    for &c in u64_chunks {
        non_ascii += (u64::from_ne_bytes(c) & 0x8080_8080_8080_8080).count_ones() as usize;
    }
    for &b in tail {
        non_ascii += usize::from(b >= 0x80);
    }
    if non_ascii == 0 {
        out.extend_from_slice(raw);
        return;
    }
    let needed = raw
        .len()
        .checked_add(non_ascii)
        .expect("UTF-8 byte length overflow");
    let old_len = out.len();
    if old_len == 0 {
        out.reserve_exact(needed);
    } else {
        out.reserve(needed);
    }
    // SAFETY: `out` has at least `needed == raw.len() + non_ascii` spare bytes. Each byte
    // `< 0x80` writes 1 byte and each byte `>= 0x80` writes 2 bytes, so total written length
    // equals `needed` exactly.
    unsafe {
        let base = out.as_mut_ptr().add(old_len);
        let mut dst = base;
        for &c in u64_chunks {
            let w = u64::from_ne_bytes(c);
            if (w & 0x8080_8080_8080_8080) == 0 {
                core::ptr::write_unaligned(dst as *mut u64, w);
                dst = dst.add(8);
            } else {
                for b in c {
                    if b < 0x80 {
                        *dst = b;
                        dst = dst.add(1);
                    } else {
                        *dst = 0xC0 | (b >> 6);
                        *dst.add(1) = 0x80 | (b & 0x3F);
                        dst = dst.add(2);
                    }
                }
            }
        }
        for &b in tail {
            if b < 0x80 {
                *dst = b;
                dst = dst.add(1);
            } else {
                *dst = 0xC0 | (b >> 6);
                *dst.add(1) = 0x80 | (b & 0x3F);
                dst = dst.add(2);
            }
        }
        debug_assert_eq!(dst.offset_from(base) as usize, needed);
        out.set_len(old_len + needed);
    }
}

#[inline(never)]
fn write_utf16_to_utf8(raw: &[u8], out: &mut Vec<u8>) {
    let chunks = raw.as_chunks::<2>().0;
    let mut buf = core::mem::take(out);
    buf.reserve(chunks.len() + (chunks.len() >> 1));
    let mut i = 0;
    while i < chunks.len() {
        let u = u16::from_le_bytes(chunks[i]);
        if u < 0x80 {
            buf.push(u as u8);
            i += 1;
        } else if u < 0x800 {
            buf.push((0xC0 | (u >> 6)) as u8);
            buf.push((0x80 | (u & 0x3F)) as u8);
            i += 1;
        } else if (0xD800..=0xDBFF).contains(&u) {
            if i + 1 < chunks.len() {
                let u2 = u16::from_le_bytes(chunks[i + 1]);
                if (0xDC00..=0xDFFF).contains(&u2) {
                    let cp = 0x10000 + (((u as u32) - 0xD800) << 10) + ((u2 as u32) - 0xDC00);
                    buf.push((0xF0 | (cp >> 18)) as u8);
                    buf.push((0x80 | ((cp >> 12) & 0x3F)) as u8);
                    buf.push((0x80 | ((cp >> 6) & 0x3F)) as u8);
                    buf.push((0x80 | (cp & 0x3F)) as u8);
                    i += 2;
                    continue;
                }
            }
            buf.extend_from_slice(&[0xEF, 0xBF, 0xBD]);
            i += 1;
        } else if (0xDC00..=0xDFFF).contains(&u) {
            buf.extend_from_slice(&[0xEF, 0xBF, 0xBD]);
            i += 1;
        } else {
            buf.push((0xE0 | (u >> 12)) as u8);
            buf.push((0x80 | ((u >> 6) & 0x3F)) as u8);
            buf.push((0x80 | (u & 0x3F)) as u8);
            i += 1;
        }
    }
    *out = buf;
}

#[cfg(test)]
mod ascii_flag_and_atom_cache_tests {
    use crate::vm::{Vm, VmConfig};
    use ibex_compile::{CompileOptions, compile_source};
    use ibex_heap::{CellHeader, FLAG_STR_ASCII, FLAG_TWO_BYTE};
    use ibex_value::Value;

    fn str_flags(vm: &Vm, ptr: ibex_value::HeapPtr32) -> u32 {
        unsafe { (*(vm.heap.ptr_to_raw(ptr) as *const CellHeader)).flags() }
    }

    #[test]
    fn flag_str_ascii_stamping_and_concat_propagation() {
        for gc_stress in [false, true] {
            let mut vm = Vm::new(VmConfig::default()).unwrap();
            vm.heap.gc_stress = gc_stress;
            vm.state.gc_stress = u32::from(gc_stress);

            // Pure ASCII inline and external strings get FLAG_STR_ASCII.
            let s_ascii = vm.alloc_str("hello_ascii").unwrap();
            assert_ne!(str_flags(&vm, s_ascii) & FLAG_STR_ASCII, 0);

            // alloc_ascii_fast never scans or sets FLAG_STR_ASCII; alloc_pure_ascii_fast does.
            let s_unflagged = vm.alloc_ascii_fast(b"unflagged_ascii").unwrap();
            assert_eq!(str_flags(&vm, s_unflagged) & FLAG_STR_ASCII, 0);
            let s_pure = unsafe { vm.alloc_pure_ascii_fast(b"pure_ascii_fast").unwrap() };
            assert_ne!(str_flags(&vm, s_pure) & FLAG_STR_ASCII, 0);

            let big_ascii = "a".repeat(20_000);
            let s_big_ascii = vm.alloc_ascii_owned(big_ascii.into_bytes()).unwrap();
            assert_ne!(str_flags(&vm, s_big_ascii) & FLAG_STR_ASCII, 0);

            // Latin-1 with high bytes (>= 0x80) and UTF-16 must NOT get FLAG_STR_ASCII.
            let s_latin1 = vm.alloc_ascii(b"caf\xe9").unwrap();
            assert_eq!(str_flags(&vm, s_latin1) & FLAG_STR_ASCII, 0);

            let big_latin1 = vec![0xe9u8; 20_000];
            let s_big_latin1 = vm.alloc_ascii_owned(big_latin1).unwrap();
            assert_eq!(str_flags(&vm, s_big_latin1) & FLAG_STR_ASCII, 0);

            let s_utf16 = vm.alloc_str("hi\u{2603}").unwrap();
            assert_ne!(str_flags(&vm, s_utf16) & FLAG_TWO_BYTE, 0);
            assert_eq!(str_flags(&vm, s_utf16) & FLAG_STR_ASCII, 0);

            // JS concat, repeat, and JSON.stringify propagate/stamp FLAG_STR_ASCII on both
            // C fast paths and Rust fallback paths (including under gc_stress).
            let ibc = compile_source(
                r#"
                const a = "abc";
                const b = "def";
                const shortAscii = a + b;
                const medA = "x".repeat(40);
                const medB = "y".repeat(40);
                const medAscii = medA + medB;
                const mixed = "abc" + String.fromCharCode(0xe9);
                const repAsciiShort = "ab".repeat(12);
                const repAsciiLong = "ab".repeat(10000);
                const repLatin1 = String.fromCharCode(0xe9).repeat(300);
                const jsonSmall = JSON.stringify({ a: 1, b: "ok" });
                const jsonPretty = JSON.stringify({ a: 1, b: "ok" }, null, 2);
                [shortAscii, medAscii, mixed, repAsciiShort, repAsciiLong, repLatin1, jsonSmall, jsonPretty];
                "#,
                &CompileOptions::default(),
            )
            .unwrap();
            let arr = vm.run_module(ibc).unwrap();
            let arr_ptr = arr.as_ptr().unwrap();
            let get_i = |vm: &Vm, i: usize| -> ibex_value::HeapPtr32 {
                crate::array::array_get(vm, arr_ptr, i).as_ptr().unwrap()
            };
            let p_short = get_i(&vm, 0);
            let p_med = get_i(&vm, 1);
            let p_mixed = get_i(&vm, 2);
            let p_rep_s = get_i(&vm, 3);
            let p_rep_l = get_i(&vm, 4);
            let p_rep_lat = get_i(&vm, 5);
            let p_json_s = get_i(&vm, 6);
            let p_json_p = get_i(&vm, 7);

            assert_ne!(str_flags(&vm, p_short) & FLAG_STR_ASCII, 0, "short concat gc_stress={gc_stress}");
            assert_ne!(str_flags(&vm, p_med) & FLAG_STR_ASCII, 0, "med concat gc_stress={gc_stress}");
            assert_ne!(str_flags(&vm, p_rep_s) & FLAG_STR_ASCII, 0, "short ascii repeat gc_stress={gc_stress}");
            assert_ne!(str_flags(&vm, p_rep_l) & FLAG_STR_ASCII, 0, "long ascii repeat gc_stress={gc_stress}");
            assert_ne!(str_flags(&vm, p_json_s) & FLAG_STR_ASCII, 0, "small json gc_stress={gc_stress}");
            assert_ne!(str_flags(&vm, p_json_p) & FLAG_STR_ASCII, 0, "pretty json gc_stress={gc_stress}");
            assert_eq!(vm.format_value(Value::from_string(p_short)), "abcdef");
            assert_eq!(vm.format_value(Value::from_string(p_med)).len(), 80);
            assert_eq!(vm.format_value(Value::from_string(p_rep_l)).len(), 20_000);
            assert_eq!(str_flags(&vm, p_mixed) & FLAG_STR_ASCII, 0, "mixed concat gc_stress={gc_stress}");
            assert_eq!(str_flags(&vm, p_rep_lat) & FLAG_STR_ASCII, 0, "latin1 repeat gc_stress={gc_stress}");
        }
    }

    #[test]
    fn write_heap_string_utf8_bytes_covers_all_kinds_and_t1b_forged_flag() {
        let mut vm = Vm::new(VmConfig::default()).unwrap();
        let ibc = compile_source(
            r#"
            const inlineAscii = "hello_world";
            const extAscii = "0123456789abcdef".repeat(1200);
            const sliceAscii = extAscii.slice(5, 25);
            const latin1 = "caf" + String.fromCharCode(0xe9);
            const utf16 = "hi\u0080\u07FF\u0800\u2603\uFFFF\uD83D\uDE00\uDBFF\uDFFF\uD800x\uDC00\uD800";
            [inlineAscii, extAscii, sliceAscii, latin1, utf16];
            "#,
            &CompileOptions::default(),
        )
        .unwrap();
        let arr = vm.run_module(ibc).unwrap();
        let arr_ptr = arr.as_ptr().unwrap();
        let mut buf = Vec::new();
        for (idx, expected) in [
            (0usize, "hello_world".to_owned()),
            (1, "0123456789abcdef".repeat(1200)),
            (2, "0123456789abcdef".repeat(1200)[5..25].to_owned()),
            (3, "caf\u{00e9}".to_owned()),
            (
                4,
                "hi\u{0080}\u{07FF}\u{0800}\u{2603}\u{FFFF}\u{1F600}\u{10FFFF}\u{FFFD}x\u{FFFD}\u{FFFD}"
                    .to_owned(),
            ),
        ] {
            let p = crate::array::array_get(&vm, arr_ptr, idx).as_ptr().unwrap();
            buf.clear();
            unsafe { vm.write_heap_string_utf8_bytes(p, &mut buf) };
            assert_eq!(buf, expected.as_bytes(), "mismatch at idx {idx}");
            // Verify appending to a non-empty buffer preserves prefix bytes on every path.
            buf.clear();
            buf.extend_from_slice(b"pre:");
            unsafe { vm.write_heap_string_utf8_bytes(p, &mut buf) };
            assert_eq!(&buf[..4], b"pre:");
            assert_eq!(&buf[4..], expected.as_bytes(), "append mismatch at idx {idx}");
        }

        // Unflagged ASCII inline string falls back to is_all_ascii scan and matches.
        let unflagged = vm.alloc_ascii_fast(b"plain_ascii").unwrap();
        assert_eq!(str_flags(&vm, unflagged) & FLAG_STR_ASCII, 0);
        buf.clear();
        unsafe { vm.write_heap_string_utf8_bytes(unflagged, &mut buf) };
        assert_eq!(buf, b"plain_ascii");

        // Multi-chunk 1-byte Latin-1 covering 8-byte ASCII fast copy, mixed chunk, and tail bytes.
        let latin1_chunks = vm
            .alloc_ascii(b"01234567caf\xe90123456789ab\xe9z")
            .unwrap();
        assert_eq!(str_flags(&vm, latin1_chunks) & FLAG_STR_ASCII, 0);
        buf.clear();
        unsafe { vm.write_heap_string_utf8_bytes(latin1_chunks, &mut buf) };
        assert_eq!(buf, "01234567caf\u{00e9}0123456789ab\u{00e9}z".as_bytes());
        buf.clear();
        buf.extend_from_slice(b"pre:");
        unsafe { vm.write_heap_string_utf8_bytes(latin1_chunks, &mut buf) };
        assert_eq!(buf, "pre:01234567caf\u{00e9}0123456789ab\u{00e9}z".as_bytes());

        // T1b containment check: forging FLAG_STR_ASCII on a Latin-1 cell copies raw bytes
        // into Vec<u8> without constructing a Rust &str (no UB, no panic).
        let forged = vm.alloc_ascii(b"caf\xe9").unwrap();
        unsafe {
            let hdr = vm.heap.ptr_to_raw(forged) as *mut CellHeader;
            (*hdr).meta |= FLAG_STR_ASCII;
        }
        buf.clear();
        unsafe { vm.write_heap_string_utf8_bytes(forged, &mut buf) };
        assert_eq!(buf, b"caf\xe9");
    }

    #[test]
    fn intern_heap_string_cache_invalidates_across_gc_template_reset_and_oom() {
        let mut vm = Vm::new(VmConfig::default()).unwrap();
        vm.heap.gc_stress = false;
        vm.state.gc_stress = 0;

        // Start from a clean nursery so offset reuse is deterministic.
        vm.sync_heap_from_state();
        vm.heap.collect_minor(&mut vm.roots).unwrap();
        vm.sync_state_from_heap();
        let tmpl = vm.capture_realm_template().unwrap();

        let s1 = vm.alloc_str("cached_key_one").unwrap();
        let a1 = unsafe { vm.roots.atoms.intern_heap_string(&vm.heap, s1) };
        let epoch0 = vm.heap.minor_gcs.wrapping_add(vm.heap.major_gcs);
        assert_eq!(vm.roots.atoms.last_heap_str, (epoch0, s1.raw(), a1));
        let a1_hit = unsafe { vm.roots.atoms.intern_heap_string(&vm.heap, s1) };
        assert_eq!(a1_hit, a1);

        // Unrooted s1 is collected by minor GC, resetting nursery_ptr to nursery_start while
        // last_heap_str still holds (epoch0, s1.raw(), a1). Allocating s2 reuses the exact
        // same nursery offset, exercising the gc_epoch check directly.
        vm.sync_heap_from_state();
        vm.heap.collect_minor(&mut vm.roots).unwrap();
        vm.sync_state_from_heap();
        let s2 = vm.alloc_str("different_key_two").unwrap();
        assert_eq!(s2.raw(), s1.raw(), "s2 must reuse s1's exact nursery offset");
        let a2 = unsafe { vm.roots.atoms.intern_heap_string(&vm.heap, s2) };
        assert_ne!(a2, a1);
        assert_eq!(vm.roots.atoms.get_str(a2), "different_key_two");
        let epoch1 = vm.heap.minor_gcs.wrapping_add(vm.heap.major_gcs);
        assert_ne!(epoch1, epoch0);
        assert_eq!(vm.roots.atoms.last_heap_str, (epoch1, s2.raw(), a2));

        // Resetting from template clears last_heap_str and rewinds nursery_ptr; allocating s3
        // at the same nursery offset as s1 must never return a stale atom.
        vm.reset_from_template(&tmpl).unwrap();
        assert_eq!(vm.roots.atoms.last_heap_str, (u64::MAX, 0, 0));
        let s3 = vm.alloc_str("after_reset_three").unwrap();
        assert_eq!(s3.raw(), s1.raw(), "s3 must reuse s1's exact nursery offset after reset");
        let a3 = unsafe { vm.roots.atoms.intern_heap_string(&vm.heap, s3) };
        assert_eq!(vm.roots.atoms.get_str(a3), "after_reset_three");

        // When atoms.oom is latched, intern_heap_string must leave last_heap_str unchanged.
        let cached_before_oom = vm.roots.atoms.last_heap_str;
        let s_oom = vm.alloc_str("oom_uncached_key").unwrap();
        vm.roots.atoms.oom = true;
        let _ = unsafe { vm.roots.atoms.intern_heap_string(&vm.heap, s_oom) };
        assert_eq!(vm.roots.atoms.last_heap_str, cached_before_oom);
    }

    #[test]
    fn snapshot_validate_rejects_forged_flag_str_ascii_and_oob_inline_len() {
        let mut vm = Vm::new(VmConfig { lockdown: false, ..VmConfig::default() }).unwrap();
        let ibc = compile_source(
            r#"
            globalThis.__latin1 = String.fromCharCode(0xe9, 0xe8, 0xe0, 0xfc);
            globalThis.__utf16 = "hi\u2603!";
            globalThis.__extLatin1 = String.fromCharCode(0xe9).repeat(20000);
            globalThis.__slice = ("0123456789abcdef".repeat(200)).slice(10, 200);
            globalThis.__oobMarker = "__FLAG_OOB_MARKER__";
            "#,
            &CompileOptions::default(),
        )
        .unwrap();
        vm.run_module(ibc).unwrap();

        // Clean snapshot round-trips (including legitimate FLAG_STR_ASCII cells).
        let clean = vm.save_snapshot().unwrap();
        let cap = 64 * 1024 * 1024;
        assert!(Vm::from_snapshot(&clean, cap).is_ok());

        for (name, expected_err) in [
            ("__latin1", "IBS0 StringInline FLAG_STR_ASCII on non-ASCII bytes"),
            ("__utf16", "inconsistent IBS0 UTF-16 StringInline len"),
            ("__extLatin1", "IBS0 StringExternal FLAG_STR_ASCII on non-ASCII bytes"),
            ("__slice", "inconsistent IBS0 StringSlice len"),
        ] {
            let mut bad_vm = Vm::from_snapshot(&clean, cap).unwrap();
            let g = Value::from_object(bad_vm.roots.intrinsics.global_obj);
            let atom = bad_vm.roots.atoms.intern(name);
            let p = crate::object::get_prop_by_atom(&mut bad_vm, g, atom)
                .as_ptr()
                .unwrap();
            unsafe {
                let hdr = bad_vm.heap.ptr_to_raw(p) as *mut CellHeader;
                (*hdr).meta |= FLAG_STR_ASCII;
            }
            let forged = bad_vm.save_snapshot().unwrap();
            let err = format!(
                "{:?}",
                Vm::from_snapshot(&forged, cap).err().expect("forged snapshot must fail")
            );
            assert!(
                err.contains(expected_err),
                "forged {name}: expected {expected_err:?}, got {err}"
            );
        }

        // Flagged StringInline whose byte_len runs past the region must skip the ASCII slice
        // check cleanly and fail on the region bounds check (no out-of-bounds panic).
        let marker = b"__FLAG_OOB_MARKER__";
        let mlen = marker.len() as u32;
        let mut oob = clean.clone();
        let mut patched = false;
        for pos in 32..oob.len().saturating_sub(marker.len()) {
            if &oob[pos..pos + marker.len()] == marker {
                let meta = u32::from_le_bytes(oob[pos - 16..pos - 12].try_into().unwrap());
                let extra = u32::from_le_bytes(oob[pos - 12..pos - 8].try_into().unwrap());
                let byte_len = u32::from_le_bytes(oob[pos - 4..pos].try_into().unwrap());
                if (meta & FLAG_STR_ASCII) != 0 && extra == mlen && byte_len == mlen {
                    let huge = 0x1000_0000u32.to_le_bytes();
                    oob[pos - 12..pos - 8].copy_from_slice(&huge);
                    oob[pos - 4..pos].copy_from_slice(&huge);
                    patched = true;
                    break;
                }
            }
        }
        assert!(patched, "failed to locate flagged StringInline marker in snapshot");
        let csum = crate::snapshot::snapshot_checksum(&oob[16..]).to_le_bytes();
        oob[8..16].copy_from_slice(&csum);
        let err = format!(
            "{:?}",
            Vm::from_snapshot(&oob, cap).err().expect("OOB StringInline must fail")
        );
        assert!(
            err.contains("IBS0 cell extends past region boundary"),
            "expected region bounds error, got {err}"
        );
    }
}
