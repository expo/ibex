//! Module-owned data for ARM64 direct threading. No executable memory or
//! changes to the wire code. A missing table selects the ordinary interpreter.
//! @ref LLP 0001#3.4 — direct threading and bounded auxiliary storage.
use crate::abi::VmState;
use crate::slow::vm_from_state;
use crate::vm::Vm;

#[derive(Default)]
pub(crate) enum DispatchMap {
    #[default]
    Cold,
    /// Large modules (`code_len > LARGE_MODULE_CODE_BYTES`) defer direct-threading
    /// allocation until they cross `LARGE_MODULE_WARMUP_ENTRIES` invocations so cold
    /// startup chunks (e.g. Metro `__d` registration chunks) do not dirty multi-MiB
    /// dispatch maps or starve hot chunks out of `MAX_MAP_BYTES`.
    Warming(u16),
    Ordinary,
    Live(Vec<usize>),
}

impl DispatchMap {
    pub(crate) fn bytes(&self) -> usize {
        match self {
            Self::Live(words) => words.capacity() * size_of::<usize>(),
            _ => 0,
        }
    }
}

// @ref LLP 0007.012#2.3 — verification proves instruction boundaries within
// each body. Here one table spans *all* bodies. Equal spans can share the
// same handlers, but a partial overlap could let an operand word serve as a
// jump target. Prove disjointness before publishing anything. Use the map
// itself as scratch so no temporary vector depends on the function count.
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
const MAX_MAP_BYTES: usize = 8 * 1024 * 1024; // All maps of a VM. The Node shims fill over 6 MiB.
const LARGE_MODULE_CODE_BYTES: usize = 64 * 1024;
const LARGE_MODULE_WARMUP_ENTRIES: u16 = 64;

fn map_bytes(code_len: usize, live: usize, max_heap: usize, free: usize) -> Option<usize> {
    let cap = (max_heap / 16).min(MAX_MAP_BYTES);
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
                let extra = *words.get(size + 1)?;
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
        let bytes = map_bytes(size, self.dispatch_map_bytes, max, free)?;
        self.heap.charge_aux(bytes).ok()?;
        let count = bytes / size_of::<usize>();
        let mut words = Vec::new();
        if words.try_reserve_exact(count).is_err() || words.capacity() != count {
            self.heap.release_aux(bytes);
            return None;
        }
        words.resize(count, 0);
        words[size + 1] = (count - size - 2) * size_of::<usize>();
        let view = m.view();
        let bodies = (0..m.num_functions()).map(|i| {
            let f = view.function_meta(i as u32).unwrap();
            (f.code_off, f.code_len)
        });
        if !disjoint_bodies(&mut words[1..=size], bodies) {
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
        assert_eq!(map_bytes(code, quota - full, heap, heap), Some(full));
        assert_eq!(map_bytes(code, quota - full + 1, heap, heap), Some(map));
        assert_eq!(map_bytes(code, 0, heap, full * 4), Some(full));
        assert_eq!(map_bytes(code, 0, heap, full * 4 - 1), Some(map));
        assert_eq!(map_bytes(code, 0, heap, map * 4 - 1), None);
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
        assert_eq!(map_bytes(code - 1, 0, heap, heap), Some(small - word));
        let cases = [(full, full), (full - 1, small), (small, small), (small - 1, map), (map, map)];
        for (size, expected) in cases {
            assert_eq!(map_bytes(code, quota - size, heap, heap), Some(expected));
            assert_eq!(map_bytes(code, 0, heap, 4 * size), Some(expected));
        }
    }

    #[test]
    fn sharing_requires_identical_bodies() {
        let valid = |ranges: &[(u32, u32)]| disjoint_bodies(&mut [0; 8], ranges.iter().copied());
        assert!(valid(&[(4, 4), (0, 4), (0, 4), (8, 0)]));
        assert!(valid(&[(0, 2), (6, 2)]));
        assert!(!valid(&[(0, 2), (0, 3)]));
        assert!(!valid(&[(1, 4), (3, 1)]));
        assert!(!valid(&[(4, 4), (2, 3)]));
        assert!(!valid(&[(1, 8)]));
        assert!(!valid(&[(u32::MAX, 2)]));
    }

    #[test]
    fn map_admission_checks_the_entire_realm_and_keeps_headroom() {
        let word = size_of::<usize>();
        let limit = MAX_MAP_BYTES;
        let heap = 32 * limit;
        assert_eq!(map_bytes(0, 0, heap, heap), None);
        assert_eq!(map_bytes(usize::MAX, 0, heap, heap), None);
        assert_eq!(map_bytes(limit / word, 0, heap, heap), None);
        assert_eq!(map_bytes(limit / word - 1, 0, heap, heap), None);
        assert_eq!(map_bytes(limit / word - 2, 0, heap, heap), Some(limit));
        assert_eq!(map_bytes(1, limit - word, heap, heap), None);
        assert_eq!(map_bytes(1, 0, 48 * word - 1, heap), None);
        assert_eq!(map_bytes(1, 0, heap, 12 * word - 1), None);
        assert_eq!(map_bytes(1, 0, heap, 12 * word), Some(3 * word));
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
}

#[cfg(test)]
#[path = "dispatch_map_tests.rs"]
mod active_tests;
