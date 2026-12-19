//! Weak identity cache for side effects of native regexp operations whose
//! return value is dead. Misses execute the original native call, including
//! its normal engine selection, errors and fuel accounting.
//! @ref LLP 0003#2-pure-rust-regexp-engine-cratesibex-vmsrcregexprs — replay exact successful charges only
use crate::abi::VmState;
use crate::builtins::BuiltinId;
use crate::regexp::{FLAG_G, FLAG_Y};
use crate::vm::Vm;
use ibex_heap::{CellKind, RegExpCell};
use ibex_value::{SmallValue, Value};

#[derive(Default, Clone, Copy)]
struct Entry {
    string: u32,
    program: u32,
    key: u32,
    end: i32,
    steps: u32,
}

#[derive(Default)]
pub(crate) struct Cache {
    entries: Vec<Entry>,
    generation: u64,
    calls: u32,
}

impl Cache {
    pub(crate) fn bytes(&self) -> usize {
        self.entries.capacity() * size_of::<Entry>()
    }

    fn prepare(&mut self, vm_generation: u64) {
        // Only tenured strings enter the cache. A minor collection cannot
        // move them. A major collection invalidates all weak identity keys.
        if self.generation != vm_generation {
            self.entries.fill(Entry::default());
            self.generation = vm_generation;
        }
    }

    #[inline]
    fn group(&mut self, string: u32, program: u32, key: u32) -> &mut [Entry] {
        let hash = (string >> 3).wrapping_mul(0x9e3779b9)
            ^ program.wrapping_mul(0x85ebca6b)
            ^ key.rotate_left(13);
        let slot = ((hash ^ (hash >> 16)) as usize & (self.entries.len() - 1)) & !3;
        &mut self.entries[slot..slot + 4]
    }
}

#[cold]
fn warm(vm: &mut Vm) -> bool {
    let cache = &mut vm.regexp_effects;
    cache.calls = cache.calls.saturating_add(1);
    if cache.calls != 1024 {
        return false;
    }
    let count = (vm.heap.max_heap_bytes / (128 * size_of::<Entry>())).min(65536);
    if count < 256 {
        return false;
    }
    let count = 1usize << count.ilog2();
    let bytes = count * size_of::<Entry>();
    if vm.heap.charge_aux(bytes).is_err() {
        return false;
    }
    if cache.entries.try_reserve_exact(count).is_err() {
        vm.heap.release_aux(bytes);
        return false;
    }
    cache.entries.resize(count, Entry::default());
    vm.kernel_aux_charged_bytes += bytes;
    true
}

#[inline(always)]
fn operation(id: u32) -> BuiltinId {
    for op in [
        BuiltinId::RegExpExec,
        BuiltinId::StringReplace,
        BuiltinId::StringSplit,
        BuiltinId::StringMatch,
    ] {
        if id == op as u32 {
            return op;
        }
    }
    BuiltinId::from_u32(id)
}

#[inline(always)]
fn effect_key(vm: &Vm, rx: Value, bid: BuiltinId, replacement: u32) -> Option<(u32, u32, bool)> {
    if !rx.is_object() {
        return None;
    }
    let ptr = rx.as_ptr()?;
    let raw = vm.heap.ptr_to_raw(ptr);
    if unsafe { (*raw.cast::<ibex_heap::CellHeader>()).kind() } != Some(CellKind::RegExp) {
        return None;
    }
    let re = unsafe { &*raw.cast::<RegExpCell>() };
    if !re.props.is_null()
        || re.header.is_frozen_cell()
        || re.proto != vm.roots.intrinsics.regexp_proto
    {
        return None;
    }
    let index = re.last_index.as_smi()?;
    let global = re.flags & FLAG_G != 0;
    let stateful = global || re.flags & FLAG_Y != 0;
    let (kind, write) = match bid {
        BuiltinId::RegExpExec => (0, stateful),
        BuiltinId::StringReplace if re.flags & FLAG_Y == 0 => (1, global),
        BuiltinId::StringMatch if global => (2, true),
        BuiltinId::StringSplit => (3, false),
        _ => return None,
    };
    if kind != 0 && vm.state.regexp_replace_valid_epoch != vm.shapes.proto_epoch {
        return None;
    }
    // A replacement may expand captures or exceed the string length limit.
    // Store its aligned tenured identity in the otherwise unused start bits.
    let start = if kind == 1 {
        if replacement == 0
            || vm.heap.is_nursery(ibex_value::HeapPtr32::new(replacement))
            || !vm.regexps.get(re.header.extra)?.named_groups.is_empty()
        {
            return None;
        }
        replacement >> 3
    } else if kind == 0 && stateful {
        index.max(0) as u32
    } else {
        0
    };
    Some((re.header.extra, (kind << 29) | start, write))
}

// 1 hit, 0 ordinary dispatch, -1 cacheable miss. The token includes the
// collection counter because both inputs may move during ordinary dispatch.
#[unsafe(no_mangle)]
unsafe extern "C" fn ibex_lookup_regexp_effect(
    state: *mut VmState,
    rx: u64,
    text: u64,
    bid: u32,
    replacement: u32,
    token: *mut u64,
) -> i32 {
    let mut guard = unsafe { crate::slow::vm_from_state(state) };
    let vm = &mut *guard;
    let text = Value(text);
    if !text.is_string() || vm.available_fuel() != u64::MAX {
        return 0;
    }
    let s = text.as_ptr().unwrap();
    let bid = operation(bid);
    let Some((id, key, write)) = effect_key(vm, Value(rx), bid, replacement) else {
        return 0;
    };
    if bid == BuiltinId::StringSplit
        && !vm
            .subsystems
            .regexp
            .is_some_and(|h| (h.plain_split)(vm, Value(rx)).is_some())
    {
        return 0;
    }
    if vm.heap.is_nursery(s) || (vm.regexp_effects.entries.is_empty() && !warm(vm)) {
        return 0;
    }
    vm.regexp_effects.prepare(vm.heap.major_gcs);
    let group = vm.regexp_effects.group(s.raw(), id, key);
    if let Some(e) = group
        .iter()
        .find(|e| e.string == s.raw() && e.program == id && e.key == key)
    {
        if write {
            let re = unsafe {
                &mut *vm
                    .heap
                    .ptr_to_raw(Value(rx).as_ptr().unwrap())
                    .cast::<RegExpCell>()
            };
            re.last_index = SmallValue::from_smi(e.end).unwrap();
        }
        vm.state.fuel_spent = vm.state.fuel_spent.saturating_add(u64::from(e.steps));
        return 1;
    }
    let generation = vm.heap.major_gcs.wrapping_add(vm.heap.minor_gcs);
    unsafe {
        *token = (generation << 32) | u64::from(key);
    }
    -1
}

#[unsafe(no_mangle)]
unsafe extern "C" fn ibex_save_regexp_effect(
    state: *mut VmState,
    rx: u64,
    text: u64,
    bid: u32,
    token: u64,
    steps: u64,
) {
    let mut guard = unsafe { crate::slow::vm_from_state(state) };
    let vm = &mut *guard;
    if vm.heap.major_gcs.wrapping_add(vm.heap.minor_gcs) as u32 != (token >> 32) as u32
        || steps > u32::MAX as u64
        || vm.regexp_effects.entries.is_empty()
    {
        return;
    }
    let Some((program, _, _)) = effect_key(vm, Value(rx), operation(bid), (token as u32) << 3)
    else {
        return;
    };
    let re = unsafe {
        &*vm.heap
            .ptr_to_raw(Value(rx).as_ptr().unwrap())
            .cast::<RegExpCell>()
    };
    let Some(end) = re.last_index.as_smi() else {
        return;
    };
    let string = Value(text).as_ptr().unwrap().raw();
    let key = token as u32;
    let group = vm.regexp_effects.group(string, program, key);
    let at = group
        .iter()
        .position(|e| e.string == 0)
        .unwrap_or((string >> 5) as usize & 3);
    group[at] = Entry {
        string,
        program,
        key,
        end,
        steps: steps as u32,
    };
}

// The caller checked the method and packed storage. No allocations or JS
// calls while the array data pointer is borrowed. Stop before a miss.
#[unsafe(no_mangle)]
unsafe extern "C" fn ibex_regexp_stream(
    state: *mut VmState,
    rx: u64,
    bid: u32,
    replacement: u32,
    data: *const u8,
    count: u32,
) -> u32 {
    let mut guard = unsafe { crate::slow::vm_from_state(state) };
    let vm = &mut *guard;
    let bid = operation(bid);
    if vm.regexp_effects.entries.is_empty() || vm.available_fuel() != u64::MAX {
        return 0;
    }
    let Some((id, mut key, write)) = effect_key(vm, Value(rx), bid, replacement) else {
        return 0;
    };
    if bid == BuiltinId::StringSplit
        && !vm
            .subsystems
            .regexp
            .is_some_and(|h| (h.plain_split)(vm, Value(rx)).is_some())
    {
        return 0;
    }
    let cache = &mut vm.regexp_effects;
    cache.prepare(vm.heap.major_gcs);
    let mut end = 0;
    let mut steps = 0u64;
    let mut done = 0;
    for i in 0..count.min(4096) {
        let sv = unsafe { data.add(i as usize * 4).cast::<u32>().read_unaligned() };
        if sv & 7 != 1 || sv == 1 {
            break;
        }
        let string = sv & !7;
        let group = cache.group(string, id, key);
        let Some(e) = group
            .iter()
            .find(|e| e.string == string && e.program == id && e.key == key)
        else {
            break;
        };
        steps += u64::from(e.steps);
        end = e.end;
        if write && bid == BuiltinId::RegExpExec {
            key = end as u32;
        }
        done += 1;
    }
    if done != 0 {
        if write {
            let re = unsafe {
                &mut *vm
                    .heap
                    .ptr_to_raw(Value(rx).as_ptr().unwrap())
                    .cast::<RegExpCell>()
            };
            re.last_index = SmallValue::from_smi(end).unwrap();
        }
        vm.state.fuel_spent = vm.state.fuel_spent.saturating_add(steps);
    }
    done
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn replay_stops_at_non_string_and_expires_on_major_collection() {
        let mut vm = Vm::new(crate::VmConfig::default()).unwrap();
        let text = Value::from_string(vm.alloc_str("abc").unwrap());
        let root = vm.push_root(text);
        vm.collect_major().unwrap();
        let rx = crate::regexp_js::alloc_regexp(&mut vm, "a", "g").unwrap();
        let text = vm.root_at(root);
        let bid = BuiltinId::RegExpExec as u32;
        vm.regexp_effects.calls = 1023;
        vm.state.fuel_remaining_u64 = u64::MAX;
        vm.state.vm_ptr = (&mut vm as *mut Vm).cast();
        let mut token = 0;
        let lookup = |vm: &mut Vm, token: &mut u64| unsafe {
            ibex_lookup_regexp_effect(&mut *vm.state, rx.raw(), text.raw(), bid, 0, token)
        };
        assert_eq!(lookup(&mut vm, &mut token), -1);
        let ptr = rx.as_ptr().unwrap();
        crate::regexp_js::set_regexp_last_index(&mut vm, ptr, Value::from_f64(1.0)).unwrap();
        unsafe { ibex_save_regexp_effect(&mut *vm.state, rx.raw(), text.raw(), bid, token, 11) };
        assert_eq!(lookup(&mut vm, &mut token), -1);
        crate::regexp_js::set_regexp_last_index(&mut vm, ptr, Value::from_f64(0.0)).unwrap();
        let data = [
            SmallValue::from_string(text.as_ptr().unwrap()),
            SmallValue::from_smi(2).unwrap(),
        ];
        let before = vm.state.fuel_spent;
        let done = unsafe {
            ibex_regexp_stream(&mut *vm.state, rx.raw(), bid, 0, data.as_ptr().cast(), 2)
        };
        assert_eq!(done, 1);
        assert_eq!(vm.state.fuel_spent - before, 11);
        assert_eq!(effect_key(&vm, rx, BuiltinId::RegExpExec, 0).unwrap().1, 1);
        vm.collect_major().unwrap();
        vm.regexp_effects.prepare(vm.heap.major_gcs);
        assert!(vm.regexp_effects.entries.iter().all(|e| e.string == 0));
    }
}
