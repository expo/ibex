//! @ref LLP 0004#filtered-property-copies — cache slot numbers, never heap pointers.
use crate::{abi::VmState, shape::PROP_DEFAULT, vm::Vm};

#[derive(Default, Copy, Clone)]
pub(crate) struct Plan {
    module: u32,
    site: u64,
    source: u32,
    epoch: u32,
    proto: u32,
    layout: u64,
}

// Encode the resulting shape in the high word. The low word contains the
// copy count and up to four source nibbles, in destination slot order.
fn layout(vm: &Vm, source: u32, proto: u32, excluded: &[u32]) -> Option<u64> {
    if !vm.shapes.is_valid_id(source)
        || !vm.shapes.is_valid_id(proto)
        || vm.shapes.is_dict(source)
        || vm.shapes.is_dict(proto)
        || vm.shapes.has_accessor(source)
    {
        return None;
    }
    let keys = vm.shapes.get(source).enum_cache.as_ref()?;
    if keys.has_boxed_prim || !keys.sym_keys.is_empty() || !(1..=16).contains(&keys.str_keys.len())
    {
        return None;
    }
    let module = vm.current_module()?.view();
    let mut result = vm.shapes.root_shape_id();
    let mut slots = 0u32;
    let mut count = 0;
    'key: for &(atom, slot) in &keys.str_keys {
        let name = vm.roots.atoms.get_str(atom);
        if !name.is_ascii() || name == "__proto__" || name.starts_with(|c: char| c.is_ascii_digit())
        {
            return None;
        }
        for &id in excluded {
            let item = module.string_entry(id)?;
            if item.is_two_byte {
                return None;
            }
            if item.raw == name.as_bytes() {
                continue 'key;
            }
        }
        if slot >= 16 || count == 4 || vm.shapes.lookup(proto, atom).is_some() {
            return None;
        }
        result = vm
            .shapes
            .get(result)
            .transitions
            .as_slice()
            .iter()
            .find(|&&(k, attrs, _)| k == atom && attrs == PROP_DEFAULT)?
            .2;
        if vm.shapes.lookup(result, atom)?.slot != count {
            return None;
        }
        slots |= slot << (4 * count);
        count += 1;
    }
    Some((u64::from(result) << 32) | u64::from(slots << 8 | count))
}

/// Look up a filtered copy without allocating, invoking JS, or changing the heap.
///
/// # Safety
/// The active AOT invocation owns state. The exclusions point to count
/// constant module string IDs from this function and bytecode offset.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ibex_aot_copy_layout(
    state: *mut VmState,
    site: u64,
    source: u32,
    proto: u32,
    excluded: *const u32,
    count: u32,
) -> u64 {
    let mut vm = unsafe { crate::slow::vm_from_state(state) };
    let module = vm.state.cur_module_id;
    let epoch = vm.state.proto_epoch;
    if source == 0 || epoch != vm.shapes.proto_epoch || module != vm.active_module || count > 4 {
        return 0;
    }
    let i = (source as usize) & 63;
    let p = vm.caches.filtered_copies[i];
    if p.proto == proto
        && p.source == source
        && p.epoch == epoch
        && p.module == module
        && p.site == site
    {
        return p.layout;
    }
    let ids = unsafe { core::slice::from_raw_parts(excluded, count as usize) };
    let Some(layout) = layout(&vm, source, proto, ids) else {
        return 0;
    };
    vm.caches.filtered_copies[i] = Plan {
        module,
        site,
        source,
        epoch,
        proto,
        layout,
    };
    vm.caches_dirty |= 128;
    layout
}
