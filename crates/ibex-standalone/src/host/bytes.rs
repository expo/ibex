//! @ref LLP 0019.003#32-binary-data — bulk operations over bounded Uint8Array views.
//! No guest call or allocation can intervene between validation and the last access.
use ibex_heap::{CellHeader, CellKind, EPT_KIND_BUFFER, TypedArrayCell, TypedArrayKind};
use ibex_value::{HeapPtr32, Value};
use ibex_vm::{
    Vm,
    typed_array::{
        alloc_typed_array, alloc_typed_array_view, is_typed_array_detached,
        typed_array_effective_byte_len,
    },
};

pub(super) const COMPARE: u16 = 182;
pub(super) const FIND: u16 = 183;
pub(super) const UTF8_LENGTH: u16 = 184;
pub(super) const DECODE: u16 = 185;
pub(super) const ENCODE: u16 = 186;
pub(super) const VALID: u16 = 187;
pub(super) const REPEAT: u16 = 188;
pub(super) const SWAP: u16 = 190;
pub(super) const NUMBER: u16 = 191;
pub(super) const VIEW: u16 = 195;
pub(super) const PUT: u16 = 196;
pub(super) const COPY: u16 = 197;
pub(super) const NEW: u16 = 198;
pub(super) const JOIN: u16 = 200;

pub(super) const OPS: &[(&str, u16)] = &[
    ("bufferRepeat", REPEAT),
    ("bufferValid", VALID),
    ("bufferEncode", ENCODE),
    ("bufferDecode", DECODE),
    ("bufferCompare", COMPARE),
    ("bufferFind", FIND),
    ("bufferUtf8Length", UTF8_LENGTH),
    ("bufferSwap", SWAP),
    ("bufferNumber", NUMBER),
    ("bufferView", VIEW),
    ("bufferPut", PUT),
    ("bufferCopy", COPY),
    ("bufferNew", NEW),
    ("bufferJoin", JOIN),
];

struct Span {
    handle: u32,
    offset: usize,
    len: usize,
}

fn span(vm: &Vm, view: Value) -> Option<Span> {
    if !view.is_object() {
        return None;
    }
    let ptr = vm.heap.ptr_to_raw(view.as_ptr()?);
    // SAFETY: the live argument is checked for the typed-array layout before casting.
    let header = unsafe { &*(ptr as *const CellHeader) };
    if header.kind() != Some(CellKind::TypedArray) || header.aux() != TypedArrayKind::Uint8 as u16 {
        return None;
    }
    let ta = unsafe { &*(ptr as *const TypedArrayCell) };
    if is_typed_array_detached(vm, ta) {
        return None;
    }
    Some(Span {
        handle: ta.ept_handle,
        offset: ta.byte_offset as usize,
        len: typed_array_effective_byte_len(vm, ta),
    })
}

pub(super) fn bytes(vm: &Vm, view: Value) -> Option<&[u8]> {
    let s = span(vm, view)?;
    // SAFETY: the EPT checks the generation and byte range, excluding shared memory.
    // All views are immutable for the lifetime of the VM borrow.
    unsafe {
        vm.heap
            .ept
            .resolve_subslice(s.handle, EPT_KIND_BUFFER, s.offset, s.len)
    }
}

// @ref LLP 0019.003#41-file-io — a worker cannot hold this borrow. Non-writable
// and shared destinations retain the existing copy-back behavior.
pub(super) fn read_target(vm: &mut Vm, view: Value, len: usize) -> Option<&mut [u8]> {
    let s = span(vm, view)?;
    if len > s.len {
        return None;
    }
    // SAFETY: the EPT checks generation, writable non-shared backing and bounds.
    // The exclusive VM borrow lasts through the write, without reentry or GC.
    unsafe {
        vm.heap
            .ept
            .resolve_subslice_mut(s.handle, EPT_KIND_BUFFER, s.offset, len)
    }
}

pub(super) fn index(v: Value) -> Option<usize> {
    let n = v.as_f64()?;
    (n >= 0.0 && n <= u32::MAX as f64 && n.fract() == 0.0).then_some(n as usize)
}

// Undefined asks the shim to handle shared storage or nonstandard receivers.
pub(super) fn compare(vm: &Vm, args: &[Value]) -> Option<Value> {
    let (a, b) = match *args {
        [a, b] => (bytes(vm, a)?, bytes(vm, b)?),
        [a, a0, an, b, b0, bn] => (
            bytes(vm, a)?.get(index(a0)?..index(an)?)?,
            bytes(vm, b)?.get(index(b0)?..index(bn)?)?,
        ),
        _ => return None,
    };
    Some(Value::from_f64(a.cmp(b) as i8 as f64))
}

pub(super) fn find(vm: &Vm, args: &[Value]) -> Option<Value> {
    let &[haystack, needle, start, end, reverse] = args else {
        return None;
    };
    let haystack = bytes(vm, haystack)?.get(..index(end)?)?;
    let start = index(start)?;
    let reverse = reverse.as_bool()?;
    let found = if let Some(byte) = index(needle).and_then(|n| u8::try_from(n).ok()) {
        if reverse {
            memchr::memrchr(byte, haystack.get(..=start)?)
        } else {
            memchr::memchr(byte, haystack.get(start..)?).map(|i| start + i)
        }
    } else if reverse {
        let needle = bytes(vm, needle)?;
        let end = start.checked_add(needle.len())?;
        memchr::memmem::rfind(haystack.get(..end)?, needle)
    } else {
        memchr::memmem::find(haystack.get(start..)?, bytes(vm, needle)?).map(|i| start + i)
    };
    Some(Value::from_f64(found.map_or(-1.0, |i| i as f64)))
}

/// The bytes of a view with no properties of its own, such as another `length`.
pub(super) fn plain(vm: &Vm, view: Value) -> Option<&[u8]> {
    let bytes = bytes(vm, view)?;
    // SAFETY: bytes accepts only a live typed-array cell.
    let ta = unsafe { &*(vm.heap.ptr_to_raw(view.as_ptr()?) as *const TypedArrayCell) };
    ta.props.is_null().then_some(bytes)
}

pub(super) fn ascii(vm: &Vm, value: Value) -> Option<&[u8]> {
    if !value.is_string() {
        return None;
    }
    // SAFETY: the live string is only read during this borrow of the VM.
    let (raw, wide, _, _) = unsafe { ibex_vm::string::string_parts(&vm.heap, value.as_ptr()?) };
    (!wide && raw.is_ascii()).then_some(raw)
}

/// `indexOf` and `includes` for a byte, ASCII text or another view, searching
/// from the start or a position inside the Buffer.
pub(super) fn position(vm: &mut Vm, this: Value, args: &[Value], includes: bool) -> Result<Option<Value>, Value> {
    let found = (|| {
        let (needle, from) = match *args {
            [needle] => (needle, 0),
            [needle, from] => (needle, index(from)?),
            _ => return None,
        };
        let haystack = plain(vm, this)?;
        let rest = haystack.get(from..).filter(|rest| !rest.is_empty())?;
        let at = if let Some(n) = index(needle) {
            memchr::memchr(n as u8, rest)
        } else {
            let needle = ascii(vm, needle).or_else(|| plain(vm, needle)).filter(|n| !n.is_empty())?;
            memchr::memmem::find(rest, needle)
        };
        Some((at.map(|i| from + i), rest.len()))
    })();
    let Some((at, len)) = found else {
        return Ok(None);
    };
    charge(vm, len)?;
    Ok(Some(if includes {
        Value::from_bool(at.is_some())
    } else {
        Value::from_f64(at.map_or(-1.0, |i| i as f64))
    }))
}

/// Fill a whole Buffer with one byte or ASCII character.
pub(super) fn fill(vm: &mut Vm, this: Value, args: &[Value]) -> Result<Option<Value>, Value> {
    let &[value] = args else { return Ok(None) };
    let byte = index(value).map(|n| n as u8).or_else(|| match ascii(vm, value)? {
        &[byte] => Some(byte),
        _ => None,
    });
    let (Some(byte), Some(len)) = (byte, plain(vm, this).map(<[u8]>::len)) else {
        return Ok(None);
    };
    let Some(target) = read_target(vm, this, len) else {
        return Ok(None);
    };
    target.fill(byte);
    charge(vm, len)?;
    Ok(Some(this))
}

// @ref LLP 0019.003#32-binary-data — add up the bytes in an array of plain
// views, or copy them in order to a target and return the count that fit.
// Undefined leaves any other list, and every error, to the shim.
pub(super) fn join(vm: &mut Vm, args: &[Value]) -> Result<Value, Value> {
    let (&[list] | &[list, _]) = args else {
        return Ok(Value::UNDEFINED);
    };
    let Some(list) = list.as_ptr().filter(|_| list.is_object()) else {
        return Ok(Value::UNDEFINED);
    };
    let count = ibex_vm::array::array_len(vm, list);
    let mut sum = 0usize;
    if let Some(&target) = args.get(1) {
        let Some(room) = span(vm, target).map(|s| s.len) else {
            return Ok(Value::UNDEFINED);
        };
        for i in 0..count {
            let source = bytes(vm, ibex_vm::array::array_get(vm, list, i)).map(|b| (b.as_ptr(), b.len().min(room - sum)));
            let (Some((from, n)), Some(to)) = (source, read_target(vm, target, room)) else {
                return Ok(Value::UNDEFINED);
            };
            // SAFETY: both ranges were just checked against live buffers, and
            // nothing has run since. The copy allows them to overlap.
            unsafe { std::ptr::copy(from, to[sum..].as_mut_ptr(), n) };
            sum += n;
            if sum == room {
                break;
            }
        }
    } else {
        if count == 0 {
            return Ok(Value::UNDEFINED);
        }
        for i in 0..count {
            let Some(len) = bytes(vm, ibex_vm::array::array_get(vm, list, i)).map(<[u8]>::len) else {
                return Ok(Value::UNDEFINED);
            };
            sum += len;
        }
    }
    charge(vm, sum.saturating_add(count * 16))?;
    Ok(Value::from_f64(sum as f64))
}

// @ref LLP 0019.003#32-binary-data — make a Buffer over fresh zeroed storage
// in one step. The shim passes the prototype, and allocates large ones itself.
pub(super) fn new(vm: &mut Vm, args: &[Value]) -> Option<Value> {
    let &[size, proto] = args else {
        return None;
    };
    let size = index(size).filter(|&n| n <= 1 << 20)?;
    with_proto(vm, proto, |vm| alloc_typed_array(vm, TypedArrayKind::Uint8, size))
}

// @ref LLP 0019.003#32-binary-data — make a Buffer over a clamped range of an
// existing view. Other receivers and index types fall back.
pub(super) fn view(vm: &mut Vm, args: &[Value]) -> Option<Value> {
    let &[source, start, end, proto] = args else {
        return None;
    };
    let len = span(vm, source)?.len;
    let clamp = |v: Value, missing: usize| {
        if v.is_undefined() {
            return Some(missing);
        }
        // The cast saturates, and takes NaN to zero.
        let n = v.as_f64()? as i64;
        Some(if n < 0 {
            len.saturating_sub(n.unsigned_abs() as usize)
        } else {
            len.min(n as usize)
        })
    };
    let (start, end) = (clamp(start, 0)?, clamp(end, len)?);
    subview(vm, source, start, end.saturating_sub(start), proto)
}

const BUFFER_PROTOTYPE: &str = "\0@bufferPrototype";

/// Let [`slice`] recognize `Buffer.prototype`, whatever else shares its methods.
pub(super) fn mark_prototype(vm: &mut Vm, proto: Value) -> Result<(), ibex_heap::gc::OutOfMemory> {
    let Some(proto) = proto.as_ptr().filter(|_| proto.is_object()) else {
        return Ok(());
    };
    let atom = vm.roots.atoms.intern_internal(BUFFER_PROTOTYPE);
    ibex_vm::object::put_own_prop_with_attrs(vm, proto, atom, Value::TRUE, 0)
}

/// `subarray` on a plain Buffer. A subclass or other view runs the shim.
pub(super) fn slice(vm: &mut Vm, this: Value, args: &[Value]) -> Option<Value> {
    span(vm, this)?;
    // SAFETY: span accepts only a live typed-array cell.
    let proto = unsafe { (*(vm.heap.ptr_to_raw(this.as_ptr()?) as *const TypedArrayCell)).proto };
    let atom = vm.roots.atoms.lookup_internal(BUFFER_PROTOTYPE)?;
    // SAFETY: a typed array's prototype is null or a live cell.
    let header = unsafe { *(vm.heap.ptr_to_raw((!proto.is_null()).then_some(proto)?) as *const CellHeader) };
    if header.kind() != Some(CellKind::Object) {
        return None;
    }
    vm.shapes.lookup(header.extra, atom)?;
    let at = |i: usize| args.get(i).copied().unwrap_or(Value::UNDEFINED);
    view(vm, &[this, at(0), at(1), Value::from_object(proto)])
}

// The caller has checked that the range lies inside a live Uint8Array.
fn subview(vm: &mut Vm, source: Value, start: usize, len: usize, proto: Value) -> Option<Value> {
    // SAFETY: span accepts only a typed-array cell, and nothing has allocated since.
    let ta = unsafe { &*(vm.heap.ptr_to_raw(source.as_ptr()?) as *const TypedArrayCell) };
    let (buffer, offset) = (ta.buffer, ta.byte_offset as usize + start);
    if buffer.is_null() {
        return None;
    }
    with_proto(vm, proto, |vm| {
        alloc_typed_array_view(vm, TypedArrayKind::Uint8, buffer, offset, len)
    })
}

// Allocating the view can move the prototype, so read it back from a root.
fn with_proto(
    vm: &mut Vm,
    proto: Value,
    alloc: impl FnOnce(&mut Vm) -> Result<HeapPtr32, ibex_heap::gc::OutOfMemory>,
) -> Option<Value> {
    let root = vm.push_root(proto);
    let view = alloc(vm);
    let proto = vm.root_at(root);
    vm.pop_roots(root);
    let (view, proto) = (view.ok()?, proto.as_ptr().filter(|_| proto.is_object())?);
    // SAFETY: both allocators return a new typed-array cell, and the rooted
    // prototype is an object.
    unsafe { ibex_vm::object::set_new_typed_array_prototype(vm, view, proto) };
    Some(Value::from_object(view))
}

// @ref LLP 0019.003#32-binary-data — encode into existing storage. Without a
// prototype, write as much as fits and return the count. With one, return a
// Buffer over the whole result, or undefined if the range cannot hold it.
pub(super) fn put(vm: &mut Vm, args: &[Value]) -> Result<Value, Value> {
    let &[target, s, mode, start, end, proto] = args else {
        return Ok(Value::UNDEFINED);
    };
    let (Some(start), Some(end), true) = (index(start), index(end), s.is_string()) else {
        return Ok(Value::UNDEFINED);
    };
    let Some(room) = end.checked_sub(start) else {
        return Ok(Value::UNDEFINED);
    };
    let mode = mode.as_f64().unwrap_or(-1.0);
    let decoded = match decoded(vm, s, mode) {
        None if mode == 0.0 => decoded(vm, s, 7.0),
        other => other,
    };
    charge_decoded(vm, s, decoded.as_deref())?;
    let Some(data) = decoded else {
        return Ok(Value::UNDEFINED);
    };
    let mut n = data.len().min(room);
    if proto.is_object() {
        if n == 0 || n < data.len() {
            return Ok(Value::UNDEFINED);
        }
    } else if mode == 6.0 {
        n &= !1;
    } else if mode == 0.0 && n < data.len() {
        // Never leave part of a character behind.
        while n > 0 && data[n] & 0xc0 == 0x80 {
            n -= 1;
        }
    }
    let Some(target_bytes) = read_target(vm, target, end) else {
        return Ok(Value::UNDEFINED);
    };
    target_bytes[start..start + n].copy_from_slice(&data[..n]);
    if !proto.is_object() {
        return Ok(Value::from_f64(n as f64));
    }
    Ok(subview(vm, target, start, n, proto).unwrap_or(Value::UNDEFINED))
}

// @ref LLP 0019.003#32-binary-data — copy between byte views, which may
// overlap. Undefined leaves coercion, range errors and shared memory to the shim.
pub(super) fn copy(vm: &mut Vm, args: &[Value]) -> Result<Value, Value> {
    let &[source, target, at, start, end] = args else {
        return Ok(Value::UNDEFINED);
    };
    let copied = (|| {
        let (at, start) = (index(at)?, index(start)?);
        let source = bytes(vm, source)?;
        let source = source.get(start..index(end)?.min(source.len()))?;
        let (from, len) = (source.as_ptr(), source.len());
        let room = span(vm, target)?.len.saturating_sub(at);
        let n = len.min(room);
        if n == 0 {
            return Some(0);
        }
        let target = read_target(vm, target, at + n)?;
        // SAFETY: both ranges were just checked against live buffers, and
        // nothing has run since. The copy allows them to overlap.
        unsafe { std::ptr::copy(from, target[at..].as_mut_ptr(), n) };
        Some(n)
    })();
    let Some(n) = copied else {
        return Ok(Value::UNDEFINED);
    };
    charge(vm, n)?;
    Ok(Value::from_f64(n as f64))
}

// @ref LLP 0019.003#32-binary-data — no intermediate DataView for a wide
// numeric operation. The last argument is a value to write, a BigInt's sign
// when reading one, or undefined to read a float. Fall back for coercions,
// bad offsets or shared memory.
pub(super) fn number(vm: &mut Vm, args: &[Value]) -> Option<Value> {
    use ibex_vm::bigint::{BigIntVal, alloc_bigint, read_bigint};
    let &[view, offset, width, le, extra] = args else {
        return None;
    };
    let start = index(offset)?;
    let range = start..start.checked_add(index(width)?)?;
    let le = le.as_bool()?;
    let ordered = |mut bytes: [u8; 8]| {
        if !le {
            bytes.reverse();
        }
        bytes
    };
    let written = if extra.is_bigint() {
        // The shim has checked that the value fits in 64 bits.
        let n = read_bigint(vm, extra.as_ptr()?);
        let limb = |i: usize| u64::from(n.limbs.get(i).copied().unwrap_or(0));
        let bits = limb(1) << 32 | limb(0);
        Some(if n.neg { bits.wrapping_neg() } else { bits })
    } else {
        extra.as_f64().map(f64::to_bits)
    };
    if let Some(bits) = written {
        let dst = read_target(vm, view, range.end)?.get_mut(range)?;
        if let Ok(dst) = <&mut [u8; 8]>::try_from(&mut *dst) {
            *dst = ordered(bits.to_le_bytes());
        } else {
            let x = f64::from_bits(bits) as f32;
            let dst = <&mut [u8; 4]>::try_from(dst).ok()?;
            *dst = if le { x.to_le_bytes() } else { x.to_be_bytes() };
        }
        return Some(Value::TRUE);
    }
    let src = bytes(vm, view)?.get(range)?;
    if let Ok(src) = <[u8; 4]>::try_from(src) {
        let x = if le { f32::from_le_bytes(src) } else { f32::from_be_bytes(src) };
        return Some(Value::from_f64(f64::from(x)));
    }
    let bits = u64::from_le_bytes(ordered(src.try_into().ok()?));
    let big = match extra.as_bool() {
        Some(true) => BigIntVal::from_i64(bits as i64),
        Some(false) => BigIntVal::from_u64(bits),
        None => return Some(Value::from_f64(f64::from_bits(bits))),
    };
    alloc_bigint(vm, &big).ok()
}

pub(super) fn utf8_length(vm: &Vm, value: Value) -> Option<Value> {
    if !value.is_string() {
        return None;
    }
    // SAFETY: this is a live string. The conversion only reads the backing storage.
    let (raw, wide, _, _) = unsafe { ibex_vm::string::string_parts(&vm.heap, value.as_ptr()?) };
    let len = if wide {
        let units = raw
            .as_chunks::<2>()
            .0
            .iter()
            .copied()
            .map(u16::from_le_bytes);
        char::decode_utf16(units)
            .map(|c| c.unwrap_or(char::REPLACEMENT_CHARACTER).len_utf8())
            .sum()
    } else if raw.is_ascii() {
        raw.len()
    } else {
        // A one-byte string can also hold Latin-1.
        raw.len() + raw.iter().filter(|b| !b.is_ascii()).count()
    };
    Some(Value::from_f64(len as f64))
}

// @ref LLP 0019.003#32-binary-data — validate the live view without
// materializing a string. The shim handles shared and detached views.
pub(super) fn valid(vm: &mut Vm, args: &[Value]) -> Result<Value, Value> {
    let &[view, ascii] = args else {
        return Ok(Value::UNDEFINED);
    };
    let Some(data) = bytes(vm, view) else {
        return Ok(Value::UNDEFINED);
    };
    let valid = if ascii.as_bool() == Some(true) {
        data.is_ascii()
    } else {
        encoding_rs::Encoding::utf8_valid_up_to(data) == data.len()
    };
    let len = data.len();
    charge(vm, len)?;
    Ok(Value::from_bool(valid))
}

// @ref LLP 0019.003#32-binary-data — the first copy has already handled
// overlap. Double the initialized prefix inside one exclusive view borrow.
pub(super) fn repeat(vm: &mut Vm, args: &[Value]) -> Result<Value, Value> {
    let &[view, start, end, size] = args else {
        return Ok(Value::FALSE);
    };
    let (Some(start), Some(end), Some(mut n)) = (index(start), index(end), index(size)) else {
        return Ok(Value::FALSE);
    };
    if n == 0 || start >= end || n >= end - start {
        return Ok(Value::FALSE);
    }
    let Some(view) = read_target(vm, view, end) else {
        return Ok(Value::FALSE);
    };
    let range = &mut view[start..];
    while n < range.len() {
        let count = n.min(range.len() - n);
        range.copy_within(..count, n);
        n += count;
    }
    charge(vm, n)?;
    Ok(Value::TRUE)
}

// @ref LLP 0019.003#32-binary-data — swap only whole words of a writable
// unshared view. Byte arrays allow odd starting addresses.
pub(super) fn swap(vm: &mut Vm, args: &[Value]) -> Result<Value, Value> {
    let &[view, width, len] = args else {
        return Ok(Value::FALSE);
    };
    let (Some(width @ (2 | 4 | 8)), Some(len)) = (index(width), index(len)) else {
        return Ok(Value::FALSE);
    };
    if !len.is_multiple_of(width) || span(vm, view).map(|s| s.len) != Some(len) {
        return Ok(Value::FALSE);
    }
    let Some(data) = read_target(vm, view, len) else {
        return Ok(Value::FALSE);
    };
    match width {
        2 => data
            .as_chunks_mut::<2>()
            .0
            .iter_mut()
            .for_each(|word| word.reverse()),
        4 => data
            .as_chunks_mut::<4>()
            .0
            .iter_mut()
            .for_each(|word| word.reverse()),
        _ => data
            .as_chunks_mut::<8>()
            .0
            .iter_mut()
            .for_each(|word| word.reverse()),
    }
    charge(vm, len)?;
    Ok(Value::TRUE)
}

pub(super) fn charge(vm: &mut Vm, len: usize) -> Result<(), Value> {
    let units = len as u64 / 2048 * 8;
    if units != 0 && vm.charge_runtime_fuel(units).is_err() {
        return Err(Value::UNDEFINED);
    }
    Ok(())
}

// The mode numbers are shared with codecMode in cli_buffer.js. Keep the
// permissive hex/Base64 fallback and TextEncoder for unsupported layouts.
pub(super) fn decode(vm: &mut Vm, args: &[Value]) -> Result<Value, Value> {
    let &[s, mode] = args else {
        return Ok(Value::UNDEFINED);
    };
    let bytes = decoded(vm, s, mode.as_f64().unwrap_or(-1.0));
    charge_decoded(vm, s, bytes.as_deref())?;
    match bytes {
        Some(bytes) => super::alloc_u8_array(vm, bytes),
        None => Ok(Value::UNDEFINED),
    }
}

// A rejected string was still scanned.
fn charge_decoded(vm: &mut Vm, s: Value, bytes: Option<&[u8]>) -> Result<(), Value> {
    let Some(ptr) = s.as_ptr().filter(|_| s.is_string()) else {
        return Ok(());
    };
    // SAFETY: this only reads the length of the live string argument.
    let len = unsafe { ibex_vm::string::string_parts(&vm.heap, ptr) }.0.len();
    charge(vm, len.max(bytes.map_or(0, <[u8]>::len)))
}

fn decoded(vm: &Vm, s: Value, mode: f64) -> Option<Vec<u8>> {
    use base64_simd::{STANDARD_NO_PAD, URL_SAFE_NO_PAD};
    if !s.is_string() {
        return None;
    }
    // SAFETY: read only the live string argument until the decoder returns owned bytes.
    let (raw, wide, _, _) = unsafe { ibex_vm::string::string_parts(&vm.heap, s.as_ptr()?) };
    let len = raw.len();
    match Some(mode) {
        Some(0.0) if !wide && raw.is_ascii() => Some(raw.to_vec()),
        // @ref LLP 0019.003#32-binary-data — keep the maximum temporary
        // allocation within the heap budget. The encoder replaces lone surrogates.
        Some(7.0) if !wide && len <= vm.heap.max_heap_bytes / 2 => {
            let mut bytes = vec![0; len * 2];
            let n = encoding_rs::mem::convert_latin1_to_utf8(raw, &mut bytes);
            bytes.truncate(n);
            Some(bytes)
        }
        #[cfg(target_endian = "little")]
        Some(7.0) if wide && len / 2 <= vm.heap.max_heap_bytes / 3 => {
            // SAFETY: every u16 bit pattern is valid. Borrow the live string
            // until conversion ends. Unaligned input retains the JS fallback.
            let ([], units, []) = (unsafe { raw.align_to::<u16>() }) else {
                return None;
            };
            let mut bytes = vec![0; units.len() * 3];
            let n = encoding_rs::mem::convert_utf16_to_utf8(units, &mut bytes);
            bytes.truncate(n);
            Some(bytes)
        }
        Some(1.0) if !wide => hex_simd::decode_to_vec(raw).ok(),
        Some(m @ (2.0 | 3.0)) if !wide => {
            // Node stops at the first padding byte, even between two valid blocks.
            let end = memchr::memchr(b'=', raw).unwrap_or(len);
            let codec = if m == 3.0 {
                URL_SAFE_NO_PAD
            } else {
                STANDARD_NO_PAD
            };
            codec.decode_to_vec(&raw[..end]).ok()
        }
        // ASCII input is an alias for Latin-1. Truncate each code unit,
        // including each half of a surrogate pair, to its low byte.
        Some(4.0 | 5.0) if wide => {
            Some(raw.as_chunks::<2>().0.iter().map(|unit| unit[0]).collect())
        }
        Some(4.0 | 5.0) => Some(raw.to_vec()),
        Some(6.0) if wide => Some(raw.to_vec()),
        Some(6.0) => Some(widen(raw)),
        _ => None,
    }
}

fn widen(data: &[u8]) -> Vec<u8> {
    data.iter().flat_map(|&b| [b, 0]).collect()
}

// @ref LLP 0019.003#32-binary-data — Buffer and file reads preserve the BOM
// and replace ill-formed sequences. Convert directly into VM string storage.
enum Text {
    Ascii(Vec<u8>),
    Wide(Vec<u8>),
}

impl Text {
    fn wide(input: &[u8]) -> Self {
        // encoding_rs needs one extra unit. Keep the original byte allocation
        // for the VM, including on hosts where u8 and u16 have different alignment.
        let mut raw = vec![0u8; (input.len() + 1) * 2 + 1];
        // SAFETY: every u16 bit pattern is valid. The aligned slice is exclusive
        // until conversion ends. A one-byte prefix still leaves len + 1 units.
        let (prefix, units, _) = unsafe { raw.align_to_mut::<u16>() };
        let start = prefix.len();
        let n = encoding_rs::mem::convert_utf8_to_utf16(input, units);
        #[cfg(target_endian = "big")]
        for unit in &mut units[..n] {
            *unit = unit.to_le();
        }
        if start != 0 {
            raw.copy_within(start..start + n * 2, 0);
        }
        raw.truncate(n * 2);
        Self::Wide(raw)
    }

    fn charged(self, vm: &mut Vm, len: usize) -> Result<Value, Value> {
        charge(vm, len)?;
        self.finish(vm)
    }

    fn finish(self, vm: &mut Vm) -> Result<Value, Value> {
        match self {
            Self::Ascii(data) => vm.alloc_ascii_owned(data),
            Self::Wide(data) => vm.alloc_utf16_raw(data),
        }
        .map(Value::from_string)
        .map_err(|_| super::throw_io(vm, "Out of memory allocating string"))
    }
}

pub(super) fn file_text(vm: &mut Vm, data: Vec<u8>) -> Result<Value, Value> {
    if data.is_ascii() {
        Text::Ascii(data).finish(vm)
    } else {
        Text::wide(&data).finish(vm)
    }
}

fn hex(data: &[u8]) -> Text {
    Text::Ascii(hex_simd::encode_to_string(data, hex_simd::AsciiCase::Lower).into_bytes())
}

// @ref LLP 0019.003#32-binary-data — shared byte inputs cannot be borrowed
// as Rust slices. Read only the view's bytes using the VM's atomic copy.
#[cfg(any(feature = "crypto", feature = "zlib"))]
pub(super) fn copy_input(vm: &mut Vm, view: Value) -> Result<Vec<u8>, Value> {
    #[cfg(feature = "workers")]
    if let Some(s) = span(vm, view)
        && vm.heap.ept.is_shared_buffer(s.handle)
        && let Some((backing, offset, len)) =
            ibex_vm::typed_array_shared::ta_shared_backing_and_range(vm, view.as_ptr().unwrap())
        && (offset, len) == (s.offset, s.len)
    {
        let mut data = vec![0; len];
        if backing.read_bytes_relaxed(offset, &mut data) {
            return Ok(data);
        }
    }
    super::extract_bytes(vm, view)
}

#[cfg(feature = "crypto")]
pub(super) fn hex_digest(vm: &mut Vm, data: &[u8]) -> Result<Value, Value> {
    hex(data).charged(vm, data.len())
}

/// Pass on the bytes of a view, or the UTF-8 encoding of a short string.
#[cfg(feature = "crypto")]
pub(super) fn with_input<R>(
    vm: &mut Vm,
    value: Value,
    f: impl FnOnce(&[u8]) -> R,
) -> Result<R, Value> {
    if value.is_string() {
        let data = decoded(vm, value, 0.0).or_else(|| decoded(vm, value, 7.0));
        charge_decoded(vm, value, data.as_deref())?;
        return Ok(f(&match data {
            Some(data) => data,
            None => ibex_vm::coerce::to_string_val(vm, value)?.into_bytes(),
        }));
    }
    if let Some(data) = bytes(vm, value) {
        return Ok(f(data));
    }
    Ok(f(&copy_input(vm, value)?))
}

pub(super) fn encode(vm: &mut Vm, args: &[Value]) -> Result<Value, Value> {
    let &[view, mode, start, end] = args else {
        return Ok(Value::UNDEFINED);
    };
    let Some(data) = bytes(vm, view).and_then(|b| b.get(index(start)?..index(end)?)) else {
        return Ok(Value::UNDEFINED);
    };
    let len = data.len();
    // The result owns its bytes before charging fuel or allocating on the heap.
    let text = match mode.as_f64() {
        Some(0.0) if data.is_ascii() => Text::Ascii(data.to_vec()),
        Some(0.0) => Text::wide(data),
        Some(1.0) => hex(data),
        Some(2.0) => Text::Ascii(base64_simd::STANDARD.encode_to_string(data).into_bytes()),
        Some(3.0) => Text::Ascii(
            base64_simd::URL_SAFE_NO_PAD
                .encode_to_string(data)
                .into_bytes(),
        ),
        Some(4.0) if data.is_ascii() => Text::Ascii(data.to_vec()),
        Some(4.0) => Text::Wide(widen(data)),
        Some(5.0) => Text::Ascii(data.iter().map(|b| b & 127).collect()),
        // Drop the odd trailing byte without replacing unpaired surrogates.
        Some(6.0) => Text::Wide(data[..len & !1].to_vec()),
        _ => return Ok(Value::UNDEFINED),
    };
    text.charged(vm, len)
}
