//! Direct answers for short shim functions, tried before their JavaScript body.
//!
//! @ref LLP 0019.003#3-built-in-identity-and-discovery — a leaf answers only
//! ordinary inputs. Everything else, including every error, runs the shim.
use super::bytes::ascii;
use ibex_heap::{CellHeader, CellKind, OutOfMemory};
use ibex_value::Value;
use ibex_vm::bigint::{BigIntVal, alloc_bigint, read_bigint};
use ibex_vm::object::put_own_prop_with_attrs;
use ibex_vm::{Vm, host_leaf};

pub(super) const MAKE: u16 = 199;

const TEXT: u16 = host_leaf::CAPTURED + 1;
const EQUALS: u16 = TEXT + 1;
const COMPARE: u16 = TEXT + 2;
const BYTE_LENGTH: u16 = TEXT + 3;
const NORMALIZE: u16 = TEXT + 4;
const JOIN: u16 = TEXT + 5;
const RESOLVE: u16 = TEXT + 6;
const DIRNAME: u16 = TEXT + 7;
const BASENAME: u16 = TEXT + 8;
const EXTNAME: u16 = TEXT + 9;
const IS_ABSOLUTE: u16 = TEXT + 10;
const TIMING_SAFE_EQUAL: u16 = TEXT + 11;
const RANDOM_UUID: u16 = TEXT + 12;
const WRITE: u16 = TEXT + 13;
const HRTIME: u16 = TEXT + 14;
const ASYNC_CONTEXT: u16 = TEXT + 15;
const RELATIVE: u16 = TEXT + 16;
const SUBARRAY: u16 = TEXT + 17;
const INDEX_OF: u16 = TEXT + 18;
const INCLUDES: u16 = TEXT + 19;
const FILL: u16 = TEXT + 20;
const COPY: u16 = TEXT + 21;
#[cfg(feature = "zlib")]
const CRC32: u16 = TEXT + 22;
const ALLOC: u16 = TEXT + 23;
const ALLOC_UNSAFE: u16 = TEXT + 24;
const FROM: u16 = TEXT + 25;
const CONCAT: u16 = TEXT + 26;
const IS_BUFFER: u16 = TEXT + 27;
const STRIP: u16 = TEXT + 28;
const QUEUE_MICROTASK: u16 = TEXT + 29;
const CLOCK: u16 = TEXT + 30;

// A 64-bit integer in a byte view: this base, then the bits below.
const BIGINT: u16 = 64;
const SIGNED: u16 = 1;
const LITTLE_ENDIAN: u16 = 2;
const STORE: u16 = 4;

const NAMES: &[(&str, u16)] = &[
    ("same", host_leaf::SAME),
    ("captured", host_leaf::CAPTURED),
    ("text", TEXT),
    ("equals", EQUALS),
    ("compare", COMPARE),
    ("byteLength", BYTE_LENGTH),
    ("normalize", NORMALIZE),
    ("join", JOIN),
    ("resolve", RESOLVE),
    ("dirname", DIRNAME),
    ("basename", BASENAME),
    ("extname", EXTNAME),
    ("isAbsolute", IS_ABSOLUTE),
    ("timingSafeEqual", TIMING_SAFE_EQUAL),
    ("randomUUID", RANDOM_UUID),
    ("write", WRITE),
    ("hrtime", HRTIME),
    ("asyncContext", ASYNC_CONTEXT),
    ("relative", RELATIVE),
    ("subarray", SUBARRAY),
    ("indexOf", INDEX_OF),
    ("includes", INCLUDES),
    ("fill", FILL),
    ("copy", COPY),
    ("alloc", ALLOC),
    ("allocUnsafe", ALLOC_UNSAFE),
    ("from", FROM),
    ("concat", CONCAT),
    ("isBuffer", IS_BUFFER),
    ("strip", STRIP),
    ("queueMicrotask", QUEUE_MICROTASK),
    #[cfg(feature = "zlib")]
    ("crc32", CRC32),
];

/// Longer paths run the shim, which charges fuel for its work.
const MAX_PATH: usize = 2048;

fn path(vm: &Vm, value: Value) -> Option<&[u8]> {
    ascii(vm, value).filter(|s| s.len() <= MAX_PATH)
}

/// `host.leaf(fallback, operation, name, owner, state)`. Return the fallback
/// itself when this build has no such leaf. Only `subarray`, which marks a
/// prototype, and the first pool operation, which marks `Buffer`, need an owner.
pub(super) fn make(vm: &mut Vm, args: &[Value]) -> Result<Value, Value> {
    let &[fallback, op, name, ref owner @ ..] = args else {
        return Err(super::throw_io(vm, "Missing leaf arguments"));
    };
    let leaf = match op.as_f64() {
        Some(n) if (0.0..32.0).contains(&n) => Some(host_leaf::NUMBER | n as u16),
        Some(n) if (64.0..72.0).contains(&n) => Some(n as u16),
        _ => ascii(vm, op)
            .and_then(|op| NAMES.iter().find(|(name, _)| name.as_bytes() == op))
            .map(|&(_, leaf)| leaf),
    };
    // Copy the name before allocating.
    let name = ascii(vm, name).and_then(|s| String::from_utf8(s.to_vec()).ok());
    let (Some(leaf), Some(name), true) = (leaf, name, host_leaf::is_closure(vm, fallback)) else {
        return Ok(fallback);
    };
    let mut scope = vm.root_scope();
    let fallback = scope.root(fallback);
    let marked = match *owner {
        [owner, ref state @ ..] => super::bytes::mark(scope.vm(), owner, state.first().copied()),
        [] => Ok(()),
    };
    let fallback = scope.get(fallback);
    marked
        .and_then(|()| host_leaf::alloc(scope.vm(), fallback, leaf, &name))
        .map_err(|_| super::throw_io(scope.vm(), "Out of memory allocating function"))
}

fn encoding(vm: &Vm, value: Option<&Value>) -> Option<f64> {
    let Some(&value) = value.filter(|v| !v.is_undefined()) else {
        return Some(0.0);
    };
    // The modes of `codecMode` in cli_buffer.js.
    Some(match ascii(vm, value)? {
        b"utf8" | b"utf-8" => 0.0,
        b"hex" => 1.0,
        b"base64" => 2.0,
        b"base64url" => 3.0,
        b"latin1" | b"binary" => 4.0,
        b"ascii" => 5.0,
        _ => return None,
    })
}

fn text(vm: &mut Vm, this: Value, args: &[Value]) -> Result<Option<Value>, Value> {
    let Some((mode, len)) =
        encoding(vm, args.first()).zip(super::bytes::bytes(vm, this).map(<[u8]>::len))
    else {
        return Ok(None);
    };
    let bound = |i: usize, default: usize| match args.get(i) {
        None => Some(default),
        Some(v) if v.is_undefined() => Some(default),
        Some(v) => super::bytes::index(*v).map(|n| n.min(len)),
    };
    let (Some(start), Some(end)) = (bound(1, 0), bound(2, len)) else {
        return Ok(None);
    };
    if start > end {
        return Ok(None);
    }
    let range = [
        this,
        Value::from_f64(mode),
        Value::from_f64(start as f64),
        Value::from_f64(end as f64),
    ];
    let text = super::bytes::encode(vm, &range)?;
    Ok(text.is_string().then_some(text))
}

/// Write a short ASCII string that fits, as UTF-8.
fn write(vm: &mut Vm, this: Value, args: &[Value]) -> Option<Value> {
    let (text, start) = match *args {
        [text] => (text, 0),
        [text, at] => (text, super::bytes::index(at)?),
        _ => return None,
    };
    let mut copy = [0; 128];
    let source = ascii(vm, text)?;
    let len = source.len();
    copy.get_mut(..len)?.copy_from_slice(source);
    super::bytes::read_target(vm, this, start.checked_add(len)?)?[start..].copy_from_slice(&copy[..len]);
    Some(Value::from_f64(len as f64))
}

/// The byte range of a 64-bit integer at an optional offset.
fn word(at: Option<&Value>) -> Option<core::ops::Range<usize>> {
    let start = match at {
        Some(at) if !at.is_undefined() => super::bytes::index(*at)?,
        _ => 0,
    };
    Some(start..start.checked_add(8)?)
}

fn read_word(vm: &Vm, leaf: u16, this: Value, args: &[Value]) -> Option<BigIntVal> {
    let raw = super::bytes::bytes(vm, this)?.get(word(args.first())?)?;
    let raw = raw.try_into().ok()?;
    let bits = if leaf & LITTLE_ENDIAN != 0 { u64::from_le_bytes(raw) } else { u64::from_be_bytes(raw) };
    Some(if leaf & SIGNED != 0 {
        BigIntVal::from_i64(bits as i64)
    } else {
        BigIntVal::from_u64(bits)
    })
}

fn write_word(vm: &mut Vm, leaf: u16, this: Value, args: &[Value]) -> Option<Value> {
    let range = word(args.get(1))?;
    let value = args.first().filter(|v| v.is_bigint())?;
    let n = read_bigint(vm, value.as_ptr()?);
    let magnitude = match n.limbs[..] {
        [] => 0,
        [low] => u64::from(low),
        [low, high] => u64::from(high) << 32 | u64::from(low),
        _ => return None,
    };
    let fits = match (leaf & SIGNED != 0, n.neg) {
        (true, true) => magnitude <= 1 << 63,
        (true, false) => magnitude < 1 << 63,
        (false, neg) => !neg || magnitude == 0,
    };
    if !fits {
        return None;
    }
    let bits = if n.neg { magnitude.wrapping_neg() } else { magnitude };
    let raw = if leaf & LITTLE_ENDIAN != 0 { bits.to_le_bytes() } else { bits.to_be_bytes() };
    let end = range.end;
    super::bytes::read_target(vm, this, end)?[range].copy_from_slice(&raw);
    Some(Value::from_f64(end as f64))
}

// A failed allocation can still have moved the arguments, so it must throw.
fn allocate_bigint(vm: &mut Vm, value: &BigIntVal) -> Result<Option<Value>, Value> {
    alloc_bigint(vm, value)
        .map(Some)
        .map_err(|_| super::throw_io(vm, "Out of memory allocating BigInt"))
}

/// `basename` without a suffix. POSIX paths only, as for every path leaf.
fn last(s: &[u8]) -> &[u8] {
    let s = trim(s);
    &s[memchr::memrchr(b'/', s).map_or(0, |i| i + 1)..]
}

/// Drop trailing separators, which leaves the root empty.
fn trim(s: &[u8]) -> &[u8] {
    let end = s.iter().rposition(|&b| b != b'/').map_or(0, |i| i + 1);
    &s[..end]
}

fn dirname(s: &[u8]) -> &[u8] {
    let root = usize::from(s.first() == Some(&b'/'));
    let end = trim(s).len().max(root);
    let slash = memchr::memrchr(b'/', &s[..end]);
    if root == 1 && slash == Some(1) {
        return b"//";
    }
    match &s[..slash.unwrap_or(0).max(root)] {
        b"" => b".",
        dir => dir,
    }
}

fn basename<'a>(s: &'a [u8], suffix: &[u8]) -> &'a [u8] {
    let base = last(s);
    if suffix == s {
        b""
    } else if base.len() > suffix.len() {
        base.strip_suffix(suffix).unwrap_or(base)
    } else {
        base
    }
}

fn extname(s: &[u8]) -> &[u8] {
    let base = last(s);
    match memchr::memrchr(b'.', base) {
        None | Some(0) => b"",
        Some(_) if base == b".." => b"",
        Some(dot) => &base[dot..],
    }
}

/// Whether a path is already in normal form, apart from a trailing separator.
fn simple(s: &[u8]) -> bool {
    s.first().is_some_and(|&b| b != b'.')
        && !s
            .windows(2)
            .any(|w| w[0] == b'/' && matches!(w[1], b'/' | b'.'))
}

fn normalize(s: &[u8]) -> Vec<u8> {
    let absolute = s.first() == Some(&b'/');
    let mut out = Vec::with_capacity(s.len() + 2);
    if absolute {
        out.push(b'/');
    }
    super::strings::reduce(s, absolute, &mut out);
    if out.is_empty() {
        out.push(b'.');
    }
    if s.ends_with(b"/") && out != b"/" {
        out.push(b'/');
    }
    out
}

fn join(vm: &Vm, args: &[Value]) -> Option<Vec<u8>> {
    let mut joined = Vec::with_capacity(128);
    for &arg in args {
        let part = path(vm, arg)?;
        if part.is_empty() {
            continue;
        }
        if !joined.is_empty() {
            joined.push(b'/');
        }
        joined.extend_from_slice(part);
        if joined.len() > MAX_PATH {
            return None;
        }
    }
    Some(if simple(&joined) {
        joined
    } else {
        normalize(&joined)
    })
}

/// Resolve against an absolute argument. The shim supplies the working directory.
fn resolve(vm: &Vm, args: &[Value]) -> Option<Vec<u8>> {
    let mut first = args.len();
    loop {
        first = first.checked_sub(1)?;
        if path(vm, args[first])?.first() == Some(&b'/') {
            break;
        }
    }
    let mut joined = Vec::with_capacity(128);
    for &arg in &args[first..] {
        joined.extend_from_slice(path(vm, arg)?);
        joined.push(b'/');
        if joined.len() > MAX_PATH {
            return None;
        }
    }
    let mut out = Vec::with_capacity(joined.len());
    out.push(b'/');
    super::strings::reduce(&joined, true, &mut out);
    Some(out)
}

/// The way from one absolute path to another.
fn relative(vm: &Vm, args: &[Value]) -> Option<Vec<u8>> {
    let &[from, to] = args else { return None };
    let from = resolve(vm, &[from])?;
    let to = resolve(vm, &[to])?;
    let names = |s: &[u8]| s.split(|&b| b == b'/').filter(|name| !name.is_empty()).count();
    let mut shared = 0;
    for (i, (a, b)) in from.iter().chain(b"/").zip(to.iter().chain(b"/")).enumerate() {
        if a != b {
            break;
        }
        if *a == b'/' {
            shared = i;
        }
    }
    let up = names(from.get(shared..)?);
    let down = to.get(shared..)?;
    let down = down.strip_prefix(b"/").unwrap_or(down);
    let mut out = Vec::with_capacity(up * 3 + down.len());
    for _ in 0..up {
        out.extend_from_slice(b"../");
    }
    out.extend_from_slice(down);
    if out.ends_with(b"/") {
        out.pop();
    }
    Some(out)
}

/// Return part of a path. A short part is copied without a heap allocation.
fn part(
    vm: &mut Vm,
    value: Value,
    select: impl FnOnce(&[u8]) -> &[u8],
) -> Result<Option<Value>, Value> {
    let Some(whole) = path(vm, value) else {
        return Ok(None);
    };
    let text = select(whole);
    let mut short = [0; 128];
    if let Some(copy) = short.get_mut(..text.len()) {
        copy.copy_from_slice(text);
        return allocate(vm, copy);
    }
    let text = text.to_vec();
    allocate(vm, &text)
}

/// Marks the one object that `performance.now` answers for.
const CLOCK_OWNER: &str = "\0@performance";

/// Give the realm's clock a native entry. The shims reach the VM after
/// lockdown has frozen its prototype, so this runs before.
pub(super) fn install_clock(vm: &mut Vm) -> Result<(), OutOfMemory> {
    let clock = vm.get_global("performance");
    let Some(owner) = clock.as_ptr().filter(|_| clock.is_object()) else { return Ok(()) };
    let mut scope = vm.root_scope();
    let proto = ibex_vm::es2024_ops::prototype_of(scope.vm(), clock);
    let proto = scope.root(Value::from_object(proto));
    let atom = scope.vm().roots.atoms.intern_internal(CLOCK_OWNER);
    put_own_prop_with_attrs(scope.vm(), owner, atom, Value::TRUE, 0)?;
    let atom = scope.vm().roots.atoms.intern("now");
    let target = scope.get(proto);
    let now = ibex_vm::object::get_prop_by_atom(scope.vm(), target, atom);
    if !host_leaf::is_closure(scope.vm(), now) {
        return Ok(());
    }
    let now = host_leaf::alloc(scope.vm(), now, CLOCK, "now")?;
    let target = scope.get_ptr(proto);
    put_own_prop_with_attrs(scope.vm(), target, atom, now, ibex_vm::shape::PROP_NON_ENUM)
}

fn is_clock(vm: &Vm, this: Value) -> bool {
    this.is_object()
        && this.as_ptr().zip(super::bytes::mark_atom(vm, CLOCK_OWNER, 2)).is_some_and(|(p, atom)| {
            // SAFETY: an object value refers to a live cell.
            let header = unsafe { *(vm.heap.ptr_to_raw(p) as *const CellHeader) };
            header.kind() == Some(CellKind::Object) && vm.shapes.lookup(header.extra, atom).is_some()
        })
}

fn allocate(vm: &mut Vm, text: &[u8]) -> Result<Option<Value>, Value> {
    vm.alloc_ascii_fast(text)
        .map(|s| Some(Value::from_string(s)))
        .map_err(|_| super::throw_io(vm, "Out of memory allocating path"))
}

pub(super) fn answer(
    vm: &mut Vm,
    leaf: u16,
    this: Value,
    args: &[Value],
) -> Result<Option<Value>, Value> {
    let first = args.first().copied().unwrap_or(Value::UNDEFINED);
    let owned = match leaf {
        TEXT => return text(vm, this, args),
        EQUALS | COMPARE => {
            let &[other] = args else { return Ok(None) };
            return Ok(super::bytes::compare(vm, &[this, other]).map(|order| {
                if leaf == EQUALS {
                    Value::from_bool(order.as_f64() == Some(0.0))
                } else {
                    order
                }
            }));
        }
        WRITE => return Ok(write(vm, this, args)),
        SUBARRAY => return Ok(super::bytes::slice(vm, this, args)),
        INDEX_OF | INCLUDES => return super::bytes::position(vm, this, args, leaf == INCLUDES),
        FILL => return super::bytes::fill(vm, this, args),
        IS_BUFFER => return Ok(super::bytes::is_buffer(vm, first)),
        // Every control sequence starts with one of two characters.
        STRIP => return Ok(ascii(vm, first).filter(|s| !s.contains(&0x1b)).map(|_| first)),
        QUEUE_MICROTASK => {
            return ibex_vm::promise::queue_host_callback(vm, first)
                .map(|queued| queued.then_some(Value::UNDEFINED))
                .map_err(|_| super::throw_io(vm, "Out of memory queueing a microtask"));
        }
        ALLOC => return super::pool::alloc(vm, this, args),
        ALLOC_UNSAFE => return super::pool::alloc_unsafe(vm, this, args),
        FROM => return super::pool::from(vm, this, args),
        CONCAT => return super::pool::concat(vm, this, args),
        COPY => {
            let whole = super::bytes::plain(vm, this).map(|b| Value::from_f64(b.len() as f64));
            let (&[target, ref rest @ ..], Some(whole)) = (args, whole) else { return Ok(None) };
            let at = |i: usize, default| rest.get(i).copied().filter(|v| !v.is_undefined()).unwrap_or(default);
            let zero = Value::from_f64(0.0);
            let copied = super::bytes::copy(vm, &[this, target, at(0, zero), at(1, zero), at(2, whole)])?;
            return Ok(Some(copied).filter(|v| !v.is_undefined()));
        }
        #[cfg(feature = "zlib")]
        CRC32 => return super::zlib_ops::crc32(vm, args),
        ASYNC_CONTEXT => {
            return Ok(ibex_vm::promise::replace_async_context(vm, first).then_some(Value::UNDEFINED));
        }
        BIGINT..=71 if leaf & STORE != 0 => return Ok(write_word(vm, leaf, this, args)),
        BIGINT..=71 => {
            return match read_word(vm, leaf, this, args) {
                Some(value) => allocate_bigint(vm, &value),
                None => Ok(None),
            };
        }
        HRTIME => {
            let ns = super::START_INSTANT.with(|t| t.borrow().map(|t| t.elapsed().as_nanos() as u64));
            return allocate_bigint(vm, &BigIntVal::from_u64(ns.unwrap_or(0)));
        }
        BYTE_LENGTH => {
            return Ok(match encoding(vm, args.get(1)) {
                Some(0.0) => super::bytes::utf8_length(vm, first),
                _ => None,
            });
        }
        CLOCK => return Ok(is_clock(vm, this).then(|| Value::from_f64(vm.perf_now_ms()))),
        IS_ABSOLUTE => {
            return Ok(path(vm, first).map(|s| Value::from_bool(s.first() == Some(&b'/'))));
        }
        #[cfg(feature = "crypto")]
        TIMING_SAFE_EQUAL => {
            let &[a, b] = args else { return Ok(None) };
            let views = super::bytes::bytes(vm, a).zip(super::bytes::bytes(vm, b));
            return Ok(views
                .and_then(|(a, b)| super::crypto_ops::equal(a, b))
                .map(Value::from_bool));
        }
        #[cfg(feature = "crypto")]
        RANDOM_UUID if args.is_empty() => return super::crypto_ops::uuid(vm, false).map(Some),
        NORMALIZE => match path(vm, first) {
            Some(s) if simple(s) => return Ok(Some(first)),
            Some(s) => Some(normalize(s)),
            None => None,
        },
        JOIN => join(vm, args),
        RESOLVE => resolve(vm, args),
        RELATIVE => relative(vm, args),
        DIRNAME => return part(vm, first, dirname),
        EXTNAME => return part(vm, first, extname),
        BASENAME => match args.get(1) {
            Some(suffix) if !suffix.is_undefined() => {
                let Some((s, suffix)) = path(vm, first).zip(path(vm, *suffix)) else {
                    return Ok(None);
                };
                Some(basename(s, suffix).to_vec())
            }
            _ => return part(vm, first, last),
        },
        _ => None,
    };
    match owned {
        Some(text) => allocate(vm, &text),
        None => Ok(None),
    }
}
