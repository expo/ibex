//! Realm `Symbol` registry (`SymbolTable`), well-known symbol constants, and `Symbol` builtins.
//!
//! Tracks `SymbolTable` host allocations against `Heap::max_heap_bytes` via `Heap::charge_aux`
//! while keeping `Symbol.for()` open for standard library compatibility.
//!
//! @ref LLP 0013#5-concrete-ibex3-gaps-closed-under-this-rfc — SymbolTable Heap::charge_aux accounting

use crate::vm::Vm;
use ibex_heap::{Heap, OutOfMemory};
use ibex_value::{SymbolId, Value};
use std::collections::{HashMap, HashSet};

// Well-known Symbol IDs (fixed across all realms & snapshots!)
pub const SYM_ITERATOR: SymbolId = SymbolId(1);
pub const SYM_ASYNC_ITERATOR: SymbolId = SymbolId(2);
pub const SYM_TO_STRING_TAG: SymbolId = SymbolId(3);
pub const SYM_TO_PRIMITIVE: SymbolId = SymbolId(4);
pub const SYM_HAS_INSTANCE: SymbolId = SymbolId(5);
pub const SYM_SPECIES: SymbolId = SymbolId(6);
pub const SYM_IS_CONCAT_SPREADABLE: SymbolId = SymbolId(7);
pub const SYM_MATCH: SymbolId = SymbolId(8);
pub const SYM_REPLACE: SymbolId = SymbolId(9);
pub const SYM_SEARCH: SymbolId = SymbolId(10);
pub const SYM_SPLIT: SymbolId = SymbolId(11);
pub const SYM_MATCH_ALL: SymbolId = SymbolId(12);
pub const SYM_UNSCOPABLES: SymbolId = SymbolId(13);
pub const SYM_DISPOSE: SymbolId = SymbolId(14);
pub const SYM_ASYNC_DISPOSE: SymbolId = SymbolId(15);

/// Internal atom key prefix for Symbol-keyed properties (filtered out of string property listings).
pub const SYMBOL_KEY_PREFIX: &str = "\0@sym:";
/// Internal atom key prefix for private `#field` slots (filtered out of ALL reflection APIs).
pub const PRIVATE_KEY_PREFIX: &str = "\0#priv_";

#[inline]
pub fn is_hidden_prop_key(name: &str) -> bool {
    name.starts_with('\0')
}

#[inline]
pub fn symbol_to_prop_key(sym: SymbolId) -> String {
    format!("{SYMBOL_KEY_PREFIX}{}", sym.0)
}

#[inline]
pub fn parse_symbol_prop_key(name: &str) -> Option<SymbolId> {
    name.strip_prefix(SYMBOL_KEY_PREFIX)
        .and_then(|s| s.parse::<u32>().ok())
        .map(SymbolId)
}

/// Realm symbol registry (unique symbols, `Symbol.for` global map, and well-known symbols).
///
/// @ref LLP 0013#5-concrete-ibex3-gaps-closed-under-this-rfc — SymbolTable Heap::charge_aux accounting
#[derive(Clone, Debug)]
pub struct SymbolTable {
    pub descriptions: Vec<Option<String>>, // index 0 unused; SymbolId(i) -> descriptions[i]
    pub global_for: HashMap<String, SymbolId>,
    pub registered: HashSet<u32>,
    pub tracked_bytes: usize,
    pub charged_bytes: usize,
}

impl Default for SymbolTable {
    fn default() -> Self {
        let mut st = Self {
            descriptions: vec![None],
            global_for: HashMap::new(),
            registered: HashSet::new(),
            tracked_bytes: 0,
            charged_bytes: 0,
        };
        for desc in [
            "Symbol.iterator",
            "Symbol.asyncIterator",
            "Symbol.toStringTag",
            "Symbol.toPrimitive",
            "Symbol.hasInstance",
            "Symbol.species",
            "Symbol.isConcatSpreadable",
            "Symbol.match",
            "Symbol.replace",
            "Symbol.search",
            "Symbol.split",
            "Symbol.matchAll",
            "Symbol.unscopables",
            "Symbol.dispose",
            "Symbol.asyncDispose",
        ] {
            st.descriptions.push(Some(desc.to_string()));
        }
        st
    }
}

impl SymbolTable {
    pub fn from_parts(
        descriptions: Vec<Option<String>>,
        global_for: HashMap<String, SymbolId>,
        registered: HashSet<u32>,
    ) -> Self {
        Self {
            descriptions,
            global_for,
            registered,
            tracked_bytes: 0,
            charged_bytes: 0,
        }
    }

    #[inline]
    fn entry_bytes(desc: Option<&str>, is_global_for: bool) -> usize {
        let base = core::mem::size_of::<Option<String>>() + desc.map_or(0, |s| s.len() + 24);
        if is_global_for {
            base + desc.map_or(0, str::len) + 64
        } else {
            base
        }
    }

    pub fn sync_to_heap(&mut self, heap: &mut Heap) -> Result<(), OutOfMemory> {
        let delta = self.pending_bytes();
        if delta > 0 {
            heap.charge_aux(delta)?;
            self.charged_bytes += delta;
        }
        Ok(())
    }

    pub fn create(&mut self, desc: Option<String>) -> SymbolId {
        self.tracked_bytes = self
            .tracked_bytes
            .saturating_add(Self::entry_bytes(desc.as_deref(), false));
        let id = self.descriptions.len() as u32;
        self.descriptions.push(desc);
        SymbolId(id)
    }

    pub(crate) fn pending_bytes(&self) -> usize {
        self.tracked_bytes.saturating_sub(self.charged_bytes)
    }

    pub fn try_create(&mut self, heap: &mut Heap, desc: Option<String>) -> Result<SymbolId, OutOfMemory> {
        let delta = Self::entry_bytes(desc.as_deref(), false);
        let charge = self.pending_bytes().saturating_add(delta);
        heap.charge_aux(charge)?;
        self.tracked_bytes = self.tracked_bytes.saturating_add(delta);
        self.charged_bytes = self.charged_bytes.saturating_add(charge);
        let id = self.descriptions.len() as u32;
        self.descriptions.push(desc);
        Ok(SymbolId(id))
    }

    pub fn symbol_for(&mut self, key: &str) -> SymbolId {
        if let Some(&id) = self.global_for.get(key) {
            return id;
        }
        let id = self.create(Some(key.to_string()));
        self.tracked_bytes = self.tracked_bytes.saturating_add(key.len() + 64);
        self.global_for.insert(key.to_string(), id);
        self.registered.insert(id.0);
        id
    }

    pub fn try_symbol_for(&mut self, heap: &mut Heap, key: &str) -> Result<SymbolId, OutOfMemory> {
        if let Some(&id) = self.global_for.get(key) {
            return Ok(id);
        }
        let delta = Self::entry_bytes(Some(key), true);
        let charge = self.pending_bytes().saturating_add(delta);
        heap.charge_aux(charge)?;
        self.tracked_bytes = self.tracked_bytes.saturating_add(delta);
        self.charged_bytes = self.charged_bytes.saturating_add(charge);
        let id = SymbolId(self.descriptions.len() as u32);
        self.descriptions.push(Some(key.to_string()));
        self.global_for.insert(key.to_string(), id);
        self.registered.insert(id.0);
        Ok(id)
    }

    pub fn key_for(&self, sym: SymbolId) -> Option<&str> {
        if !self.registered.contains(&sym.0) {
            return None;
        }
        self.descriptions.get(sym.0 as usize)?.as_deref()
    }

    pub fn is_registered(&self, sym: SymbolId) -> bool {
        self.registered.contains(&sym.0)
    }

    pub fn description(&self, sym: SymbolId) -> Option<&str> {
        self.descriptions.get(sym.0 as usize)?.as_deref()
    }

    pub fn format_symbol(&self, sym: SymbolId) -> String {
        match self.description(sym) {
            Some(d) => format!("Symbol({d})"),
            None => "Symbol()".to_string(),
        }
    }
}

/// @ref LLP 0013#5 — a rejected atom charge is terminal. Check all three
/// tables before committing. Some returns the relocated operands. The
/// caller must discard its old header and finish without caching the slot.
#[inline]
pub(crate) fn sync_symbol_property<const N: usize>(
    vm: &mut Vm,
    operands: [Value; N],
) -> Result<Option<[Value; N]>, OutOfMemory> {
    let pending = vm.roots.atoms.pending_bytes()
        .saturating_add(vm.shapes.pending_bytes())
        .saturating_add(vm.symbols.pending_bytes());
    if pending != 0
        && !vm.roots.atoms.is_oom()
        && pending > vm.heap.max_heap_bytes.saturating_sub(vm.heap.charged_bytes())
    {
        let mut scope = vm.root_scope();
        let roots = operands.map(|value| scope.root(value));
        scope.vm().collect_for_aux()?;
        scope.vm().sync_atom_aux_bytes()?;
        scope.vm().clamp_nursery_to_heap_limit();
        return Ok(Some(roots.map(|root| scope.get(root))));
    }
    vm.sync_atom_aux_bytes()?;
    if pending != 0 {
        vm.clamp_nursery_to_heap_limit();
    }
    Ok(None)
}

pub fn builtin_symbol_ctor(vm: &mut Vm, args: &[Value]) -> Result<Value, Value> {
    let desc = match args.first().copied() {
        None => None,
        Some(v) if v.is_undefined() => None,
        Some(v) => Some(crate::coerce::to_string_val(vm, v)?),
    };
    vm.sync_heap_from_state();
    // @ref LLP 0013#5 — the description is now an owned string. Reclaim
    // garbage before rejecting its charge without repeating ToString.
    let delta = SymbolTable::entry_bytes(desc.as_deref(), false);
    let charge = vm.symbols.pending_bytes().saturating_add(delta);
    if charge > vm.heap.max_heap_bytes.saturating_sub(vm.heap.charged_bytes()) {
        vm.collect_for_aux().map_err(|_| Value::UNDEFINED)?;
    }
    let Ok(id) = vm.symbols.try_create(&mut vm.heap, desc) else {
        vm.state.status = crate::abi::DISPATCH_OOM;
        return Err(Value::UNDEFINED);
    };
    vm.sync_state_from_heap();
    Ok(Value::from_symbol(id))
}

pub fn builtin_symbol_for(vm: &mut Vm, args: &[Value]) -> Result<Value, Value> {
    let arg0 = args.first().copied().unwrap_or(Value::UNDEFINED);
    let saved = vm.push_root(arg0);
    let key = match crate::coerce::to_string_val(vm, arg0) {
        Ok(k) => k,
        Err(e) => {
            vm.pop_roots(saved);
            return Err(e);
        }
    };
    vm.sync_heap_from_state();
    let Ok(id) = vm.symbols.try_symbol_for(&mut vm.heap, &key) else {
        vm.state.status = crate::abi::DISPATCH_OOM;
        vm.pop_roots(saved);
        return Err(Value::UNDEFINED);
    };
    vm.sync_state_from_heap();
    let live_arg0 = vm.root_at(saved);
    vm.pop_roots(saved);
    if live_arg0.is_string() {
        crate::pic_cache::record_by_val_get(vm, 0xFFFF_FFF9, live_arg0.as_ptr().unwrap(), id.0, 0);
    }
    Ok(Value::from_symbol(id))
}

pub fn builtin_symbol_key_for(vm: &mut Vm, args: &[Value]) -> Result<Value, Value> {
    let v = args.first().copied().unwrap_or(Value::UNDEFINED);
    let Some(sym) = v.as_symbol() else {
        return Err(vm.make_type_error("Symbol.keyFor requires a symbol"));
    };
    match vm.symbols.key_for(sym).map(|s| s.to_string()) {
        Some(k) => {
            let p = vm
                .alloc_str(&k)
                .map_err(|_| vm.make_range_error("Out of memory"))?;
            Ok(Value::from_string(p))
        }
        None => Ok(Value::UNDEFINED),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::object::{alloc_object_with_proto, get_prop_by_atom};
    use ibex_heap::CellHeader;
    use ibex_value::HeapPtr32;

    // @ref LLP 0013#5 — leave only one old string eligible for reclamation.
    fn fill_heap(vm: &mut Vm, keep_live: bool) {
        let pad = vm.alloc_str(&"x".repeat(8192)).unwrap();
        let saved = vm.push_root(Value::from_string(pad));
        vm.collect_major().unwrap();
        if !keep_live {
            vm.pop_roots(saved);
        }
        vm.heap.charge_aux(vm.heap.max_heap_bytes - vm.heap.charged_bytes()).unwrap();
        vm.sync_state_from_heap();
    }

    #[test]
    fn symbol_charge_collects_before_committing_the_description() {
        for keep_live in [false, true] {
            let mut vm = Vm::new(crate::VmConfig::default()).unwrap();
            let desc = vm.alloc_str("assignment").unwrap();
            let saved = vm.push_root(Value::from_string(desc));
            fill_heap(&mut vm, keep_live);
            let before = vm.heap.major_gcs;
            let entries = vm.symbols.descriptions.len();
            let arg = vm.root_at(saved);
            let result = builtin_symbol_ctor(&mut vm, &[arg]);
            assert_eq!(vm.heap.major_gcs, before + 1);
            if keep_live {
                assert!(result.is_err() && vm.memory_exhausted());
                assert_eq!(vm.symbols.descriptions.len(), entries);
            } else {
                let id = result.unwrap().as_symbol().unwrap();
                assert_eq!(vm.symbols.description(id), Some("assignment"));
                assert_eq!(vm.symbols.descriptions.len(), entries + 1);
                assert_eq!(vm.symbols.charged_bytes, vm.symbols.tracked_bytes);
            }
            assert!(vm.heap.charged_bytes() <= vm.heap.max_heap_bytes);
        }
    }

    #[test]
    fn symbol_read_collects_for_pending_shapes_even_with_a_known_key() {
        let mut vm = Vm::new(crate::VmConfig::default()).unwrap();
        let key = builtin_symbol_ctor(&mut vm, &[]).unwrap();
        let atom = vm.roots.atoms.intern_symbol(key.as_symbol().unwrap());
        vm.sync_atom_aux_bytes().unwrap();
        let obj = Value::from_object(alloc_object_with_proto(&mut vm, HeapPtr32::NULL, 4).unwrap());
        let saved = vm.push_root(obj);
        crate::object::put_prop_with_ic(&mut vm, obj, atom, obj, None).unwrap();
        fill_heap(&mut vm, false);
        let before = vm.heap.major_gcs;
        vm.shapes.new_root_shape();
        assert!(vm.shapes.pending_bytes() > 0);
        assert_eq!(vm.roots.atoms.pending_bytes(), 0);
        let obj = vm.root_at(saved);
        let ptr = obj.as_ptr().unwrap();
        let hdr = unsafe { *vm.heap.ptr_to_raw(ptr).cast::<CellHeader>() };
        let result = crate::pic_cache::fast_get_by_val_symbol(&mut vm, obj, ptr, hdr, key);
        assert_eq!(vm.heap.major_gcs, before + 1);
        assert_ne!(vm.root_at(saved), obj);
        assert_eq!(result, Some(vm.root_at(saved).raw()));
        assert_eq!(vm.shapes.pending_bytes(), 0);
        assert!(vm.heap.charged_bytes() <= vm.heap.max_heap_bytes);
    }

    #[test]
    fn symbol_store_reloads_both_operands_after_collecting_for_the_atom() {
        for keep_live in [false, true] {
            let mut vm = Vm::new(crate::VmConfig::default()).unwrap();
            let key = builtin_symbol_ctor(&mut vm, &[]).unwrap();
            let roots = [(); 2].map(|_| {
                let ptr = alloc_object_with_proto(&mut vm, HeapPtr32::NULL, 4).unwrap();
                vm.push_root(Value::from_object(ptr))
            });
            fill_heap(&mut vm, keep_live);
            let before = vm.heap.major_gcs;
            let [obj, rhs] = roots.map(|r| vm.root_at(r));
            let hdr = unsafe { *vm.heap.ptr_to_raw(obj.as_ptr().unwrap()).cast::<CellHeader>() };
            let result = crate::fast_paths::fast_put_by_val_symbol(&mut vm, obj, hdr, key, rhs, true).unwrap();
            assert_eq!(vm.heap.major_gcs, before + 1);
            if keep_live {
                assert!(result.is_err() && vm.memory_exhausted());
            } else {
                result.unwrap();
                let [live, value] = roots.map(|r| vm.root_at(r));
                assert_ne!(live, obj);
                assert_ne!(value, rhs);
                let atom = vm.roots.atoms.lookup_symbol(key.as_symbol().unwrap()).unwrap();
                assert_eq!(get_prop_by_atom(&mut vm, live, atom), value);
                assert_eq!(vm.roots.atoms.pending_bytes(), 0);
            }
            assert!(vm.heap.charged_bytes() <= vm.heap.max_heap_bytes);
        }
    }
}
