//! Module-owned data for ARM64 direct threading. No executable memory or
//! changes to the wire code. A missing table selects the ordinary interpreter.
//! @ref LLP 0001#3.4 — direct threading and bounded auxiliary storage.
use crate::abi::VmState;
use crate::slow::vm_from_state;
use crate::vm::Vm;
use std::alloc::{Layout, alloc_zeroed, dealloc};
use std::ptr::NonNull;
use std::sync::OnceLock;

/// Process-wide initial direct-threading handler table (`ready[op] ? L_observe : targets[op]`)
/// published once by `ibex_dispatch_enter` via `ibex_dispatch_map_init_verified`.
static DISPATCH_INITIAL: OnceLock<[usize; 256]> = OnceLock::new();

/// Raw-pointer-owned zeroed `usize` buffer for ARM64 direct-threading maps.
///
/// Storing a `NonNull<usize>` directly (rather than `Box<[usize]>`) preserves raw-pointer
/// provenance across moves and avoids creating `&mut [usize]` over the whole map while an
/// outer C dispatcher holds a `bias` pointer into it.
pub(crate) struct DispatchWords {
    ptr: NonNull<usize>,
    len: usize,
}

// SAFETY: `DispatchWords` owns its heap allocation exclusively; only the owning VM accesses it.
unsafe impl Send for DispatchWords {}

impl DispatchWords {
    fn try_alloc_zeroed(len: usize) -> Option<Self> {
        if len == 0 {
            return None;
        }
        let layout = Layout::array::<usize>(len).ok()?;
        // SAFETY: `len > 0` and `size_of::<usize>() > 0`.
        let raw = unsafe { alloc_zeroed(layout) }.cast::<usize>();
        let ptr = NonNull::new(raw)?;
        Some(Self { ptr, len })
    }

    #[inline]
    pub(crate) fn len(&self) -> usize {
        self.len
    }

    #[inline]
    pub(crate) fn as_ptr(&self) -> *const usize {
        self.ptr.as_ptr()
    }

    #[inline]
    pub(crate) fn as_mut_ptr(&self) -> *mut usize {
        self.ptr.as_ptr()
    }

    #[inline]
    pub(crate) fn read(&self, idx: usize) -> Option<usize> {
        if idx >= self.len {
            return None;
        }
        // SAFETY: `idx < self.len` and the allocation is valid for `self.len` words.
        Some(unsafe { *self.ptr.as_ptr().add(idx) })
    }

    #[inline]
    fn write(&self, idx: usize, val: usize) {
        assert!(idx < self.len);
        // SAFETY: `idx < self.len` and no concurrent reader/writer aliases this slot.
        unsafe { *self.ptr.as_ptr().add(idx) = val };
    }

    #[cfg(test)]
    pub(crate) fn as_slice(&self) -> &[usize] {
        // SAFETY: tests only inspect the map while no C dispatcher is executing.
        unsafe { core::slice::from_raw_parts(self.ptr.as_ptr(), self.len) }
    }
}

impl Drop for DispatchWords {
    fn drop(&mut self) {
        if self.len == 0 {
            return;
        }
        let layout = Layout::array::<usize>(self.len).expect("valid DispatchWords layout");
        // SAFETY: allocated with `alloc_zeroed(layout)` in `try_alloc_zeroed`.
        unsafe { dealloc(self.ptr.as_ptr().cast::<u8>(), layout) };
    }
}

#[derive(Default)]
pub(crate) enum DispatchMap {
    #[default]
    Cold,
    /// Large modules (`code_len > LARGE_MODULE_CODE_BYTES`) defer direct-threading
    /// allocation until they cross `LARGE_MODULE_WARMUP_ENTRIES` invocations so cold
    /// startup chunks (e.g. Metro `__d` registration chunks) do not dirty multi-MiB
    /// dispatch maps or starve hot chunks out of `VmConfig::max_dispatch_map_bytes`.
    Warming(u16),
    Ordinary,
    Live(DispatchWords),
}

impl DispatchMap {
    pub(crate) fn bytes(&self) -> usize {
        match self {
            Self::Live(words) => words.len() * size_of::<usize>(),
            _ => 0,
        }
    }
}

/// Fast zero-write disjointness check for bytecode modules whose functions appear in
/// non-decreasing `code_off` order (the universal layout emitted by `ibex-compile`).
///
/// Returns `Some(true)` if proven disjoint (or identically shared) without touching the
/// demand-zeroed dispatch map, `Some(false)` if invalid, or `None` if unsorted so the
/// caller tries [`sorted_vec_disjoint_bodies`] (bounded by `free / 4`) before falling
/// back to [`disjoint_bodies`].
fn sorted_disjoint_bodies(size: usize, functions: impl Iterator<Item = (u32, u32)>) -> Option<bool> {
    let mut has_prev = false;
    let mut prev_off = 0usize;
    let mut prev_end = 0usize;
    for (offset, length) in functions {
        let Some(end) = offset.checked_add(length) else {
            return Some(false);
        };
        let off = offset as usize;
        let end = end as usize;
        if end > size {
            return Some(false);
        }
        if length == 0 {
            continue;
        }
        if has_prev {
            if off < prev_off {
                return None;
            }
            if off == prev_off {
                if end != prev_end {
                    return Some(false);
                }
                continue;
            }
            if off < prev_end {
                return Some(false);
            }
        }
        has_prev = true;
        prev_off = off;
        prev_end = end;
    }
    Some(true)
}

/// Zero-write disjointness check for modules with out-of-order or deduplicated function bodies
/// (e.g. `ibex-bc` exact bytecode body deduplication, where identical bodies share an earlier
/// `code_off`). Allocates only a temporary `(code_off, code_len)` slice bounded by `max_bytes`
/// so untouched pages of demand-zeroed `DispatchWords` remain unallocated in physical RAM.
fn sorted_vec_disjoint_bodies(
    size: usize,
    nf: usize,
    max_bytes: usize,
    functions: impl Iterator<Item = (u32, u32)>,
) -> Option<bool> {
    let needed = nf.checked_mul(size_of::<(u32, u32)>())?;
    if needed > max_bytes {
        return None;
    }
    let mut spans: Vec<(u32, u32)> = Vec::new();
    spans.try_reserve_exact(nf).ok()?;
    for (offset, length) in functions {
        let Some(end) = offset.checked_add(length) else {
            return Some(false);
        };
        if end as usize > size {
            return Some(false);
        }
        if length != 0 {
            spans.push((offset, length));
        }
    }
    spans.sort_unstable();
    let mut prev: Option<(usize, usize)> = None;
    for (offset, length) in spans {
        let off = offset as usize;
        let end = off + length as usize;
        if let Some((poff, pend)) = prev {
            if off == poff {
                if end != pend {
                    return Some(false);
                }
                continue;
            }
            if off < pend {
                return Some(false);
            }
        }
        prev = Some((off, end));
    }
    Some(true)
}

fn fill_function_slice(
    words: &DispatchWords,
    code: &[u8],
    code_off: u32,
    code_len: u32,
    init: &[usize; 256],
    overwrite: bool,
) {
    let off = code_off as usize;
    let len = code_len as usize;
    if len == 0 {
        return;
    }
    let Some(end) = off.checked_add(len) else {
        return;
    };
    if end > code.len() || 1 + end > words.len() {
        return;
    }
    // Identical shared bodies (proven by `disjoint_bodies`) must not be reinitialized
    // once populated, as the interpreter may have promoted handlers in place.
    if !overwrite && words.read(1 + off).unwrap_or(0) != 0 {
        return;
    }
    for i in off..end {
        words.write(1 + i, init[code[i] as usize]);
    }
}

/// Populate the direct-threading slice for a single newly verified function when the
/// module already has an initialized `DispatchMap::Live`.
pub(crate) fn init_verified_function(
    m: &mut crate::modules_rt::LoadedModule,
    code_off: u32,
    code_len: u32,
) {
    let DispatchMap::Live(words) = &m.dispatch_map else {
        return;
    };
    if words.read(0).unwrap_or(0) == 0 {
        return;
    }
    let Some(init) = DISPATCH_INITIAL.get() else {
        return;
    };
    let Some(code) = m
        .bytes
        .get(m.header.code_off as usize..)
        .and_then(|s| s.get(..m.header.code_len as usize))
    else {
        return;
    };
    fill_function_slice(words, code, code_off, code_len, init, false);
}

// @ref LLP 0007.012#2.3 — verification proves instruction boundaries within
// each body. Here one table spans *all* bodies. Equal spans can share the
// same handlers, but a partial overlap could let an operand word serve as a
// jump target. Prove disjointness before publishing anything. Used as the
// final fallback when both `sorted_disjoint_bodies` and the `free / 4`-bounded
// `sorted_vec_disjoint_bodies` check decline, using the map itself as scratch.
fn disjoint_bodies(ends: &mut [usize], functions: impl Iterator<Item = (u32, u32)>) -> bool {
    for (offset, length) in functions {
        let Some(end) = offset.checked_add(length) else {
            return false;
        };
        let end = end as usize;
        if end > ends.len() {
            return false;
        }
        if length == 0 {
            continue;
        }
        let mark = &mut ends[offset as usize];
        if *mark != 0 && *mark != end {
            return false;
        }
        *mark = end;
    }
    let mut limit = 0;
    for (offset, &end) in ends.iter().enumerate() {
        if end != 0 {
            if offset < limit {
                return false;
            }
            limit = end;
        }
    }
    true
}

// @ref LLP 0001#3.4 — one byte count after the handler array describes
// optional module-private integer scratch. The interpreter verifies the
// size before use. Even on admission failure leave the ordinary plan path
// available. Avoid an outsized charge on small modules.
const INTEGER_BYTES: usize = 1152;
const THREADED_BYTES: usize = 10 * 1024;
#[cfg(test)]
const MAX_MAP_BYTES: usize = 8 * 1024 * 1024; // Default aggregate quota across all maps of a VM.
const LARGE_MODULE_CODE_BYTES: usize = 64 * 1024;
const LARGE_MODULE_WARMUP_ENTRIES: u16 = 64;

fn map_bytes(
    code_len: usize,
    live: usize,
    max_heap: usize,
    free: usize,
    max_map_bytes: usize,
) -> Option<usize> {
    let cap = (max_heap / 16).min(max_map_bytes);
    let available = cap.saturating_sub(live).min(free / 4);
    let bytes = code_len.checked_add(2)?.checked_mul(size_of::<usize>())?;
    if code_len == 0 || bytes > available {
        return None;
    }
    // The larger suffix can never exceed a quarter of the handler map.
    // JIT builds omit the integer-plan tail because loops compile via OSR.
    if !cfg!(feature = "jit") && bytes >= 4 * THREADED_BYTES && available - bytes >= THREADED_BYTES {
        return Some(bytes + THREADED_BYTES);
    }
    if !cfg!(feature = "jit") && code_len >= INTEGER_BYTES && available - bytes >= INTEGER_BYTES {
        return Some(bytes + INTEGER_BYTES);
    }
    Some(bytes)
}

impl Vm {
    fn map_dispatch(&mut self) -> Option<(*mut usize, *const u8, usize)> {
        let m = self.modules.get_mut(self.active_module as usize)?;
        if self.max_dispatch_map_bytes == 0 {
            m.dispatch_map = DispatchMap::Ordinary;
            return None;
        }
        let size = m.header.code_len as usize;
        let code = m
            .bytes
            .get(m.header.code_off as usize..)?
            .get(..size)?
            .as_ptr();
        // A nested invocation can run in a different module. Never replace
        // or resize a live allocation while an outer dispatcher may hold it.
        match &mut m.dispatch_map {
            DispatchMap::Live(words) => {
                let extra = words.read(size + 1)?;
                let actual = (words.len() - size - 2) * size_of::<usize>();
                return (extra == actual).then_some((words.as_mut_ptr(), code, size));
            }
            DispatchMap::Ordinary => return None,
            DispatchMap::Cold if size > LARGE_MODULE_CODE_BYTES => {
                m.dispatch_map = DispatchMap::Warming(1);
                return None;
            }
            DispatchMap::Warming(entries) if *entries < LARGE_MODULE_WARMUP_ENTRIES => {
                *entries += 1;
                return None;
            }
            DispatchMap::Cold | DispatchMap::Warming(_) => {}
        }

        // Try at most once per module, even on malformed input or a tight
        // heap. Admission never collects, consumes fuel or latches OOM.
        m.dispatch_map = DispatchMap::Ordinary;
        let max = self.heap.max_heap_bytes;
        let free = max.saturating_sub(self.heap.charged_bytes());
        let bytes = map_bytes(size, self.dispatch_map_bytes, max, free, self.max_dispatch_map_bytes)?;
        self.heap.charge_aux(bytes).ok()?;
        let count = bytes / size_of::<usize>();
        let Some(words) = DispatchWords::try_alloc_zeroed(count) else {
            self.heap.release_aux(bytes);
            return None;
        };
        words.write(size + 1, (count - size - 2) * size_of::<usize>());
        let view = m.view();
        let bodies = (0..m.num_functions()).map(|i| {
            let f = view.function_meta_no_exc(i as u32).unwrap();
            (f.code_off, f.code_len)
        });
        let valid = sorted_disjoint_bodies(size, bodies)
            .or_else(|| {
                let bodies = (0..m.num_functions()).map(|i| {
                    let f = view.function_meta_no_exc(i as u32).unwrap();
                    (f.code_off, f.code_len)
                });
                sorted_vec_disjoint_bodies(size, m.num_functions(), free / 4, bodies)
            })
            .unwrap_or_else(|| {
                let bodies = (0..m.num_functions()).map(|i| {
                    let f = view.function_meta_no_exc(i as u32).unwrap();
                    (f.code_off, f.code_len)
                });
                // SAFETY: `words` is freshly allocated and not yet exposed to C; `1 + size < count`.
                let scratch = unsafe { core::slice::from_raw_parts_mut(words.as_mut_ptr().add(1), size) };
                let ok = disjoint_bodies(scratch, bodies);
                if ok {
                    scratch.fill(0);
                }
                ok
            });
        if !valid {
            self.heap.release_aux(bytes);
            return None;
        }
        let base = words.as_mut_ptr();
        m.dispatch_map = DispatchMap::Live(words);
        self.dispatch_map_bytes += bytes;
        self.kernel_aux_charged_bytes += bytes;
        self.clamp_nursery_to_heap_limit();
        Some((base, code, size))
    }
}

/// # Safety
/// The caller holds the active VM and a valid 256-entry `initial` handler table
/// belonging to `ibex_dispatch_enter`.
#[unsafe(no_mangle)]
pub(crate) unsafe extern "C" fn ibex_dispatch_map_init_verified(
    state: *mut VmState,
    targets: usize,
    initial: *const usize,
) {
    let init_slice: [usize; 256] = unsafe { *(initial as *const [usize; 256]) };
    let _ = DISPATCH_INITIAL.get_or_init(|| init_slice);
    let mut vm = unsafe { vm_from_state(state) };
    let active = vm.active_module as usize;
    let Some(m) = vm.modules.get_mut(active) else {
        return;
    };
    let Some(code) = m
        .bytes
        .get(m.header.code_off as usize..)
        .and_then(|s| s.get(..m.header.code_len as usize))
    else {
        return;
    };
    let view = ibex_bc::ModuleView { bytes: &m.bytes, header: m.header };
    let DispatchMap::Live(words) = &m.dispatch_map else {
        return;
    };
    let overwrite = words.read(0).unwrap_or(0) != 0;
    for (fid, f) in m.funcs.iter().enumerate() {
        if !f.code.is_null()
            && let Some(meta) = view.function_meta_no_exc(fid as u32)
        {
            fill_function_slice(words, code, meta.code_off, meta.code_len, &init_slice, overwrite);
        }
    }
    words.write(0, targets);
}

/// # Safety
/// The caller holds the active VM and two valid, disjoint output pointers.
/// The returned allocation belongs to the active module. Only this VM's C
/// interpreter may update it. It contains no pointers into the GC cage.
#[unsafe(no_mangle)]
pub(crate) unsafe extern "C" fn ibex_dispatch_map(
    state: *mut VmState,
    code_out: *mut *const u8,
    len_out: *mut usize,
) -> *mut usize {
    let mut vm = unsafe { vm_from_state(state) };
    let Some((base, code, size)) = vm.map_dispatch() else {
        return core::ptr::null_mut();
    };
    unsafe {
        *code_out = code;
        *len_out = size;
    }
    base
}

/// @ref LLP 0006.005#1-zero-ambient-authority--hardened-primordials-native-lockdown — immutable own methods.
///
/// The map retains only a precompiled label. Realm template rewind discards
/// the map even when an earlier checkpoint can restore different objects.
///
/// # Safety
/// The C interpreter holds the live state and suspends writes for this leaf.
/// The check does not allocate, invoke JavaScript or retain GC addresses.
#[unsafe(no_mangle)]
pub(crate) unsafe extern "C" fn ibex_frozen_method(
    state: *const VmState,
    receiver: u32,
    sid: u32,
    builtin: u32,
) -> u32 {
    use crate::abi;
    use crate::shape::{PROP_ACCESSOR, PROP_CONFIGURABLE, PROP_WRITABLE};
    use ibex_heap::{CellHeader, CellKind, FLAG_FROZEN, FLAG_IMMUTABLE_PROTO, NativeFnCell};

    // SAFETY: the interpreter observes this verified call in its active VM.
    let vm = unsafe { &*((*state).vm_ptr.cast::<Vm>()) };
    if !vm.locked_down || vm.active_module != vm.state.cur_module_id {
        return 0;
    }
    let Some(key) = vm
        .modules
        .get(vm.active_module as usize)
        .and_then(|m| m.mod_str_atom(sid as usize))
    else {
        return 0;
    };
    // Primitive strings and dense arrays have own length and indexed keys
    // even with no property storage. Exclude all such spellings, plus size.
    let name = vm.roots.atoms.get_str(key);
    if !name.as_bytes().first().is_some_and(u8::is_ascii_alphabetic)
        || matches!(name, "length" | "size")
    {
        return 0;
    }
    let roots = &vm.roots.intrinsics;
    let proto = match receiver {
        abi::SYNTH_SHAPE_STRING => roots.string_proto,
        abi::SYNTH_SHAPE_ARRAY => roots.array_proto,
        abi::SYNTH_SHAPE_MAP => roots.map_proto,
        abi::SYNTH_SHAPE_SET => roots.set_proto,
        _ => return 0,
    };
    if proto.is_null() {
        return 0;
    }
    // SAFETY: the prototype is a live intrinsic root.
    let hdr = unsafe { &*vm.heap.ptr_to_raw(proto).cast::<CellHeader>() };
    let frozen = FLAG_FROZEN | FLAG_IMMUTABLE_PROTO;
    if hdr.kind() != Some(CellKind::Object)
        || hdr.meta & frozen != frozen
        || vm.shapes.is_dict(hdr.extra)
    {
        return 0;
    }
    let Some(desc) = vm.shapes.lookup(hdr.extra, key) else {
        return 0;
    };
    if desc.attrs & (PROP_ACCESSOR | PROP_WRITABLE | PROP_CONFIGURABLE) != 0 {
        return 0;
    }
    let target = crate::object::read_own_slot(vm, proto, desc.slot);
    if !target.is_object() {
        return 0;
    }
    let Some(ptr) = target.as_ptr() else { return 0 };
    let raw = vm.heap.ptr_to_raw(ptr);
    // SAFETY: the value came from a live own data slot. Read the header
    // before interpreting the remainder of the cell as a native function.
    let hdr = unsafe { &*raw.cast::<CellHeader>() };
    if hdr.kind() != Some(CellKind::NativeFn) || hdr.extra != builtin || hdr.meta & frozen != frozen
    {
        return 0;
    }
    // SAFETY: the checked cell is a native function.
    u32::from(unsafe { (*raw.cast::<NativeFnCell>()).bound_cap } == 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(not(feature = "jit"))]
    #[test]
    fn integer_plan_shares_the_map_quota() {
        let code = 2 * INTEGER_BYTES;
        let map = (code + 2) * size_of::<usize>();
        let full = map + INTEGER_BYTES;
        let quota = 4 * full;
        let heap = 16 * quota;
        assert_eq!(map_bytes(code, quota - full, heap, heap, MAX_MAP_BYTES), Some(full));
        assert_eq!(map_bytes(code, quota - full + 1, heap, heap, MAX_MAP_BYTES), Some(map));
        assert_eq!(map_bytes(code, 0, heap, full * 4, MAX_MAP_BYTES), Some(full));
        assert_eq!(map_bytes(code, 0, heap, full * 4 - 1, MAX_MAP_BYTES), Some(map));
        assert_eq!(map_bytes(code, 0, heap, map * 4 - 1, MAX_MAP_BYTES), None);
    }

    #[cfg(not(feature = "jit"))]
    #[test]
    fn threaded_integer_plans_fall_back_within_both_budgets() {
        let word = size_of::<usize>();
        let map = 4 * THREADED_BYTES;
        let code = map / word - 2;
        let full = map + THREADED_BYTES;
        let small = map + INTEGER_BYTES;
        let quota = 4 * full;
        let heap = 16 * quota;
        assert_eq!(map_bytes(code - 1, 0, heap, heap, MAX_MAP_BYTES), Some(small - word));
        let cases = [(full, full), (full - 1, small), (small, small), (small - 1, map), (map, map)];
        for (size, expected) in cases {
            assert_eq!(map_bytes(code, quota - size, heap, heap, MAX_MAP_BYTES), Some(expected));
            assert_eq!(map_bytes(code, 0, heap, 4 * size, MAX_MAP_BYTES), Some(expected));
        }
    }

    #[test]
    fn sharing_requires_identical_bodies() {
        let valid = |ranges: &[(u32, u32)]| {
            let mut words = [0usize; 8];
            let expected = disjoint_bodies(&mut words, ranges.iter().copied());
            if let Some(fast) = sorted_disjoint_bodies(8, ranges.iter().copied()) {
                assert_eq!(fast, expected, "sorted fast path mismatch for {ranges:?}");
            }
            expected
        };
        assert!(valid(&[(4, 4), (0, 4), (0, 4), (8, 0)]));
        assert!(valid(&[(0, 4), (0, 4), (4, 4), (8, 0)]));
        assert!(valid(&[(0, 2), (6, 2)]));
        assert!(!valid(&[(0, 2), (0, 3)]));
        assert!(!valid(&[(1, 4), (3, 1)]));
        assert!(!valid(&[(4, 4), (2, 3)]));
        assert!(!valid(&[(1, 8)]));
        assert!(!valid(&[(u32::MAX, 2)]));
    }

    #[test]
    fn lazy_dispatch_map_leaves_unverified_functions_zeroed() {
        let src = r#"
            function used(x) { return x + 1; }
            function unused(x) { return x + 2; }
            function lazy(x) { return x + 3; }
            globalThis.__r1 = used(41);
            globalThis.__lazy = lazy;
        "#;
        let ibc = ibex_compile::compile_source(
            src,
            &ibex_compile::CompileOptions {
                is_script: true,
                ..Default::default()
            },
        )
        .expect("compile");
        let mut vm = Vm::new(crate::VmConfig {
            lockdown: false,
            ..Default::default()
        })
        .unwrap();
        let mid = vm.load_module_id(ibc).unwrap();
        vm.run_loaded_module_stepped().unwrap();
        assert_eq!(vm.get_global("__r1").as_f64(), Some(42.0));
        let (unused_off, unused_len, lazy_off) = {
            let m = &vm.modules[mid as usize];
            let view = m.view();
            let mut unused = None;
            let mut lazy = None;
            for fid in 0..m.num_functions() {
                let meta = view.function_meta(fid as u32).unwrap();
                let name = view.string_entry(meta.name_str).map(|e| e.raw).unwrap_or_default();
                if name == b"unused" {
                    unused = Some((meta.code_off as usize, meta.code_len as usize));
                } else if name == b"lazy" {
                    lazy = Some(meta.code_off as usize);
                }
            }
            (unused.unwrap().0, unused.unwrap().1, lazy.unwrap())
        };
        let DispatchMap::Live(words) = &vm.modules[mid as usize].dispatch_map else {
            panic!("expected Live dispatch map for small module");
        };
        let slice = words.as_slice();
        assert_ne!(slice[0], 0);
        // Unverified functions must stay zeroed so demand-zeroed pages stay untouched.
        assert!(slice[1 + unused_off..1 + unused_off + unused_len].iter().all(|&w| w == 0));
        assert_eq!(slice[1 + lazy_off], 0);

        // Calling `lazy` verifies it on demand and populates its dispatch slice cleanly.
        let call_ibc = ibex_compile::compile_source(
            "globalThis.__r2 = globalThis.__lazy(39);",
            &ibex_compile::CompileOptions {
                is_script: true,
                ..Default::default()
            },
        )
        .unwrap();
        vm.load_module_id(call_ibc).unwrap();
        vm.run_loaded_module_stepped().unwrap();
        assert_eq!(vm.get_global("__r2").as_f64(), Some(42.0));
        let DispatchMap::Live(words) = &vm.modules[mid as usize].dispatch_map else {
            panic!("expected Live dispatch map");
        };
        let slice = words.as_slice();
        assert_ne!(slice[1 + lazy_off], 0);
        assert!(slice[1 + unused_off..1 + unused_off + unused_len].iter().all(|&w| w == 0));
    }

    #[test]
    fn map_admission_checks_the_entire_realm_and_keeps_headroom() {
        let word = size_of::<usize>();
        let limit = MAX_MAP_BYTES;
        let heap = 32 * limit;
        assert_eq!(map_bytes(0, 0, heap, heap, MAX_MAP_BYTES), None);
        assert_eq!(map_bytes(usize::MAX, 0, heap, heap, MAX_MAP_BYTES), None);
        assert_eq!(map_bytes(limit / word, 0, heap, heap, MAX_MAP_BYTES), None);
        assert_eq!(map_bytes(limit / word - 1, 0, heap, heap, MAX_MAP_BYTES), None);
        assert_eq!(map_bytes(limit / word - 2, 0, heap, heap, MAX_MAP_BYTES), Some(limit));
        assert_eq!(map_bytes(1, limit - word, heap, heap, MAX_MAP_BYTES), None);
        assert_eq!(map_bytes(1, 0, 48 * word - 1, heap, MAX_MAP_BYTES), None);
        assert_eq!(map_bytes(1, 0, heap, 12 * word - 1, MAX_MAP_BYTES), None);
        assert_eq!(map_bytes(1, 0, heap, 12 * word, MAX_MAP_BYTES), Some(3 * word));
        assert_eq!(map_bytes(1, 0, heap, heap, 0), None);
    }

    #[test]
    fn zero_max_dispatch_map_bytes_keeps_ordinary_dispatch() {
        let ibc = ibex_compile::compile_source(
            "globalThis.__ord = 20 + 22;",
            &ibex_compile::CompileOptions {
                is_script: true,
                ..Default::default()
            },
        )
        .unwrap();
        let mut vm = Vm::new(crate::VmConfig {
            lockdown: false,
            max_dispatch_map_bytes: 0,
            ..Default::default()
        })
        .unwrap();
        let mid = vm.load_module_id(ibc).unwrap();
        vm.run_loaded_module_stepped().unwrap();
        assert_eq!(vm.get_global("__ord").as_f64(), Some(42.0));
        assert!(matches!(vm.modules[mid as usize].dispatch_map, DispatchMap::Ordinary));
        assert_eq!(vm.dispatch_map_bytes, 0);
    }

    #[test]
    fn large_modules_defer_dispatch_map_until_warmup_threshold() {
        use ibex_bc::format::{Emitter, FuncBuild, ModuleBuilder};
        use ibex_bc::opcode::Opcode;

        // Build a valid module whose code_len > LARGE_MODULE_CODE_BYTES (64 KiB).
        let mut e = Emitter::new();
        for _ in 0..33_000 {
            e.emit_u8(Opcode::LoadZero, 0);
        }
        e.emit_u8(Opcode::Ret, 0);
        let code = e.finish();
        assert!(code.len() > LARGE_MODULE_CODE_BYTES);

        let mut mb = ModuleBuilder::new();
        let name = mb.intern_string("big");
        let id = mb.add_function(FuncBuild {
            name_str: name,
            num_regs: 1,
            num_params: 0,
            num_ics: 0,
            num_upvalues: 0,
            flags: 0,
            code,
            handlers: vec![],
        });
        mb.set_entry(u32::from(id));
        let ibc = mb.finish();

        let mut vm = Vm::new(crate::VmConfig::default()).unwrap();
        let mid = vm.load_module_id(ibc).unwrap();
        vm.activate_module(mid);

        for step in 1..=LARGE_MODULE_WARMUP_ENTRIES {
            assert!(vm.map_dispatch().is_none(), "expected deferral on entry {step}");
            assert_eq!(vm.dispatch_map_bytes, 0);
        }
        assert!(vm.map_dispatch().is_some(), "expected promotion after warmup");
        assert!(vm.dispatch_map_bytes > 0);
    }

    #[test]
    fn sorted_vec_disjoint_bodies_accepts_exact_dedup_and_rejects_overlaps() {
        // Exact deduplicated identical bodies (same offset and length) are allowed.
        let dedup = [(0u32, 12u32), (12, 8), (0, 12), (20, 4), (24, 0)];
        assert_eq!(
            sorted_vec_disjoint_bodies(32, dedup.len(), 1024, dedup.into_iter()),
            Some(true)
        );
        // Same start offset with different length must be rejected.
        let mismatch = [(0u32, 12u32), (0, 10)];
        assert_eq!(
            sorted_vec_disjoint_bodies(32, mismatch.len(), 1024, mismatch.into_iter()),
            Some(false)
        );
        // Partial overlap must be rejected.
        let overlap = [(0u32, 12u32), (8, 8)];
        assert_eq!(
            sorted_vec_disjoint_bodies(32, overlap.len(), 1024, overlap.into_iter()),
            Some(false)
        );
        // Out-of-bounds body must be rejected.
        let oob = [(28u32, 8u32)];
        assert_eq!(
            sorted_vec_disjoint_bodies(32, oob.len(), 1024, oob.into_iter()),
            Some(false)
        );
        // Budget cap respected (`nf * 8 > max_bytes` returns `None`).
        assert_eq!(
            sorted_vec_disjoint_bodies(32, 4, 16, [(0u32, 4u32); 4].into_iter()),
            None
        );
    }
}

#[cfg(test)]
#[path = "dispatch_map_tests.rs"]
mod active_tests;
