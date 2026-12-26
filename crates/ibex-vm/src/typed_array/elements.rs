//! Reading and writing the numbers of a typed array, one at a time or a range at a time.
//!
//! Each access checks the view and its buffer once. Whatever that check turns down (a detached or
//! shared buffer, an index the view no longer covers, a BigInt) is left to the general code.
//!
//! @ref LLP 0019.003#32-binary-data — what one check covers, and for how long

use super::*;

/// How one kind of typed array stores a number.
trait Element: Copy {
    fn number(self) -> f64;
    fn from_number(n: f64) -> Self;
}

macro_rules! integer_element {
    ($($t:ty),*) => {$(
        impl Element for $t {
            #[inline(always)]
            fn number(self) -> f64 {
                self as f64
            }
            #[inline(always)]
            fn from_number(n: f64) -> Self {
                to_int32(n) as $t
            }
        }
    )*};
}
integer_element!(u8, i8, u16, i16, u32, i32);

macro_rules! float_element {
    ($t:ty, $number:expr, $from:expr) => {
        impl Element for $t {
            #[inline(always)]
            fn number(self) -> f64 {
                $number(self)
            }
            #[inline(always)]
            fn from_number(n: f64) -> Self {
                $from(n)
            }
        }
    };
}
#[derive(Clone, Copy)]
#[repr(transparent)]
struct Half(u16);
float_element!(f32, |x| x as f64, |n| n as f32);
float_element!(f64, |x| x, |n| n);
float_element!(Half, |x: Half| half::unpack(x.0), |n| Half(half::pack(n)));

#[derive(Clone, Copy)]
#[repr(transparent)]
struct Clamped(u8);
impl Element for Clamped {
    #[inline(always)]
    fn number(self) -> f64 {
        self.0 as f64
    }
    #[inline(always)]
    fn from_number(n: f64) -> Self {
        Self(n.clamp(0.0, 255.0).round_ties_even() as u8)
    }
}

/// Evaluate `$body` with `$E` as the element type of kind `$aux`, or `$other` for a BigInt.
macro_rules! by_kind {
    ($aux:expr, $E:ident => $body:expr, $other:expr) => {
        match $aux {
            0 => { type $E = u8; $body }
            1 => { type $E = i8; $body }
            2 => { type $E = Clamped; $body }
            3 => { type $E = i16; $body }
            4 => { type $E = u16; $body }
            5 => { type $E = i32; $body }
            6 => { type $E = u32; $body }
            7 => { type $E = f32; $body }
            8 => { type $E = f64; $body }
            11 => { type $E = Half; $body }
            _ => $other,
        }
    };
}

#[inline(always)]
fn view(vm: &Vm, ptr: HeapPtr32) -> &TypedArrayCell {
    unsafe { &*(vm.heap.ptr_to_raw(ptr) as *const TypedArrayCell) }
}

/// Where `count` elements from `first` lie in the buffer, if the view still covers them all.
#[inline(always)]
fn span(vm: &Vm, ta: &TypedArrayCell, first: usize, count: usize) -> Option<(usize, usize)> {
    if ta.buffer.is_null() {
        return None;
    }
    let ab = unsafe { &*(vm.heap.ptr_to_raw(ta.buffer) as *const ArrayBufferCell) };
    if ab.header.kind() != Some(CellKind::ArrayBuffer) || ab.ept_handle != ta.ept_handle {
        return None;
    }
    let size = typed_array_elem_size(typed_array_kind_from_u16(ta.header.aux())?);
    let (offset, buffer_len) = (ta.byte_offset as usize, ab.header.extra as usize);
    let view_end = if ta.header.flags() & FLAG_TA_AUTO_LEN != 0 {
        buffer_len
    } else {
        offset + ta.byte_len as usize
    };
    let start = offset.checked_add(first.checked_mul(size)?)?;
    let end = start.checked_add(count.checked_mul(size)?)?;
    (view_end <= buffer_len && end <= view_end).then_some((start, end))
}

#[inline(always)]
fn readable(vm: &Vm, ta: &TypedArrayCell, first: usize, count: usize) -> Option<*const u8> {
    let (start, end) = span(vm, ta, first, count)?;
    let (base, len) = vm.heap.ept.resolve_buffer_ro(ta.ept_handle)?;
    // SAFETY: the buffer is live and at least `end` bytes long.
    (end <= len).then(|| unsafe { base.add(start) })
}

#[inline(always)]
fn writable(vm: &Vm, ta: &TypedArrayCell, first: usize, count: usize) -> Option<*mut u8> {
    let (start, end) = span(vm, ta, first, count)?;
    let (base, len) = vm.heap.ept.resolve_buffer_rw(ta.ept_handle)?;
    // SAFETY: the buffer is live, writable and at least `end` bytes long.
    (end <= len).then(|| unsafe { base.add(start) })
}

#[inline(always)]
pub(super) fn load(vm: &Vm, ta: &TypedArrayCell, idx: usize) -> Option<f64> {
    let p = readable(vm, ta, idx, 1)?;
    // SAFETY: `p` is readable for one element.
    by_kind!(ta.header.aux(), E => Some(unsafe { p.cast::<E>().read_unaligned() }.number()), None)
}

/// `false` if nothing was stored.
#[inline(always)]
pub(super) fn store(vm: &Vm, ta: &TypedArrayCell, idx: usize, n: f64) -> bool {
    let Some(p) = writable(vm, ta, idx, 1) else {
        return false;
    };
    // SAFETY: `p` is writable for one element.
    by_kind!(ta.header.aux(), E => { unsafe { p.cast::<E>().write_unaligned(E::from_number(n)) }; true }, false)
}

fn load_range(vm: &Vm, ptr: HeapPtr32, first: usize, out: &mut [f64]) -> bool {
    let ta = view(vm, ptr);
    let Some(p) = readable(vm, ta, first, out.len()) else {
        return false;
    };
    by_kind!(ta.header.aux(), E => {
        for (i, n) in out.iter_mut().enumerate() {
            // SAFETY: `p` is readable for `out.len()` elements.
            *n = unsafe { p.cast::<E>().add(i).read_unaligned() }.number();
        }
        true
    }, false)
}

/// Read the numbers from index `first` on. One that can't be read any more is `NaN`, as
/// `undefined` would be.
fn read_numbers(vm: &Vm, ptr: HeapPtr32, first: usize, out: &mut [f64]) {
    if !load_range(vm, ptr, first, out) {
        for (i, n) in out.iter_mut().enumerate() {
            *n = typed_array_get_f64(vm, ptr, first + i);
        }
    }
}

/// The first `len` numbers.
pub(crate) fn numbers(vm: &Vm, ptr: HeapPtr32, len: usize) -> Vec<f64> {
    let mut out = vec![0.0; len];
    read_numbers(vm, ptr, 0, &mut out);
    out
}

/// Pass the first `len` numbers to `each` in short ranges, without a copy of them all.
pub(crate) fn for_ranges(vm: &Vm, ptr: HeapPtr32, len: usize, mut each: impl FnMut(usize, &[f64])) {
    let mut chunk = [0.0; 128];
    for at in (0..len).step_by(chunk.len()) {
        let chunk = &mut chunk[..(len - at).min(128)];
        read_numbers(vm, ptr, at, chunk);
        each(at, chunk);
    }
}

/// Store numbers from index `first` on, leaving out those that the view doesn't cover.
pub(crate) fn store_numbers(vm: &Vm, ptr: HeapPtr32, first: usize, numbers: &[f64]) {
    let ta = view(vm, ptr);
    if let Some(p) = writable(vm, ta, first, numbers.len()) {
        by_kind!(ta.header.aux(), E => {
            for (i, &n) in numbers.iter().enumerate() {
                // SAFETY: `p` is writable for `numbers.len()` elements.
                unsafe { p.cast::<E>().add(i).write_unaligned(E::from_number(n)) };
            }
        }, ());
        return;
    }
    for (i, &n) in numbers.iter().enumerate() {
        typed_array_set_f64(vm, ptr, first + i, n);
    }
}

/// Copy `count` numbers between arrays that share no buffer.
pub(crate) fn convert(vm: &Vm, src: HeapPtr32, dst: HeapPtr32, first: usize, count: usize) {
    for_ranges(vm, src, count, |at, chunk| store_numbers(vm, dst, first + at, chunk));
}

/// `false` if nothing was stored.
pub(crate) fn fill(vm: &Vm, ptr: HeapPtr32, first: usize, count: usize, n: f64) -> bool {
    let ta = view(vm, ptr);
    let Some(p) = writable(vm, ta, first, count) else {
        return false;
    };
    by_kind!(ta.header.aux(), E => {
        let item = E::from_number(n);
        for i in 0..count {
            // SAFETY: `p` is writable for `count` elements.
            unsafe { p.cast::<E>().add(i).write_unaligned(item) };
        }
        true
    }, false)
}

/// The first (or last) index in `range` of a number, compared with `===`. `NaN` finds a `NaN`.
pub(crate) fn index_of(vm: &Vm, ptr: HeapPtr32, range: core::ops::Range<usize>, last: bool, target: f64) -> Option<usize> {
    const CHUNK: usize = 64;
    let nan = target.is_nan();
    let found = |n: f64| (n == target) | (nan & n.is_nan());
    let ta = view(vm, ptr);
    let Some(p) = readable(vm, ta, range.start, range.len()) else {
        let mut range = range;
        let found = |i: &usize| found(typed_array_get_f64(vm, ptr, *i));
        return if last { range.rfind(found) } else { range.find(found) };
    };
    by_kind!(ta.header.aux(), E => {
        // SAFETY: `p` is readable for the whole range.
        let hit = |i: usize| found(unsafe { p.cast::<E>().add(i).read_unaligned() }.number());
        let (len, chunks) = (range.len(), range.len().div_ceil(CHUNK));
        for c in 0..chunks {
            let c = if last { chunks - 1 - c } else { c };
            let mut within = c * CHUNK..((c + 1) * CHUNK).min(len);
            // Without a way out in the middle, the compiler can test a chunk with vector instructions.
            if within.clone().fold(false, |any, i| any | hit(i)) {
                let at = if last { within.rfind(|&i| hit(i)) } else { within.find(|&i| hit(i)) };
                return at.map(|i| range.start + i);
            }
        }
        None
    }, None)
}

/// Reverse all `len` elements of any kind in place. `false` if nothing was changed.
pub(crate) fn reverse(vm: &Vm, ptr: HeapPtr32, len: usize) -> bool {
    let ta = view(vm, ptr);
    let Some(p) = writable(vm, ta, 0, len) else {
        return false;
    };
    // SAFETY: `p` is writable for `len` elements, and byte arrays need no alignment. Nothing else
    // refers to the buffer while this runs.
    unsafe {
        match typed_array_kind_from_u16(ta.header.aux()).map(typed_array_elem_size) {
            Some(1) => core::slice::from_raw_parts_mut(p, len).reverse(),
            Some(2) => core::slice::from_raw_parts_mut(p.cast::<[u8; 2]>(), len).reverse(),
            Some(4) => core::slice::from_raw_parts_mut(p.cast::<[u8; 4]>(), len).reverse(),
            Some(8) => core::slice::from_raw_parts_mut(p.cast::<[u8; 8]>(), len).reverse(),
            _ => return false,
        }
    }
    true
}

/// Sort the first `len` numbers in place. `false` if nothing was changed.
pub(crate) fn sort(vm: &Vm, ptr: HeapPtr32, len: usize) -> bool {
    let ta = view(vm, ptr);
    if matches!(ta.header.aux(), 9 | 10) || writable(vm, ta, 0, len).is_none() {
        return false;
    }
    let mut items = numbers(vm, ptr, len);
    sort_numbers(&mut items);
    store_numbers(vm, ptr, 0, &items);
    true
}

/// Sort a copy that no script can see: ascending, with `-0` before `+0` and `NaN` last.
pub(crate) fn sort_numbers(items: &mut [f64]) {
    // As an integer, a number sorts by its size once the other bits of a negative one are flipped.
    // So one sort does for every kind, and BigInt arrays already bring it.
    let flip = |bits: i64| bits ^ ((bits >> 63) as u64 >> 1) as i64;
    // SAFETY: an `i64` has the size and alignment of an `f64`, and any bits are valid for both.
    let keys = unsafe { core::slice::from_raw_parts_mut(items.as_mut_ptr().cast::<i64>(), items.len()) };
    for key in keys.iter_mut() {
        let n = f64::from_bits(*key as u64);
        *key = flip(if n.is_nan() { f64::NAN.to_bits() as i64 & i64::MAX } else { *key });
    }
    keys.sort_unstable();
    for key in keys.iter_mut() {
        *key = flip(*key);
    }
}
