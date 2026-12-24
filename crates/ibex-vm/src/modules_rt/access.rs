//! Accessor helpers for [`LoadedModule`] sparse metadata tables.

use ibex_bc::{FunctionMeta, ModuleView};

use crate::abi::Pic4;

use super::LoadedModule;

impl LoadedModule {
    /// O(1) view over an already header-verified module (avoids O(N) re-verification on every lookup).
    #[inline]
    pub fn view(&self) -> ModuleView<'_> {
        ModuleView {
            bytes: &self.bytes,
            header: self.header,
        }
    }

    /// Decode `FunctionMeta` directly from immutable `.ibc` bytes on demand.
    #[inline]
    pub fn function_meta(&self, idx: usize) -> Option<FunctionMeta> {
        u32::try_from(idx).ok().and_then(|id| self.view().function_meta(id))
    }

    /// Number of functions declared in this module.
    #[inline]
    pub fn num_functions(&self) -> usize {
        self.header.num_functions as usize
    }

    /// Iterate all decoded `FunctionMeta` headers in function-index order.
    #[inline]
    pub fn function_metas(&self) -> impl Iterator<Item = FunctionMeta> + '_ {
        (0..self.header.num_functions).filter_map(|id| self.view().function_meta(id))
    }

    /// Read allocated inline-cache slots for `fn_id`, if any have been materialized.
    #[inline]
    pub fn ics(&self, fn_id: u32) -> Option<&[Pic4]> {
        self.ics_storage.get(&fn_id).map(|b| &**b)
    }

    /// Mutably borrow allocated inline-cache slots for `fn_id`, if materialized.
    #[inline]
    pub fn ics_mut(&mut self, fn_id: u32) -> Option<&mut [Pic4]> {
        self.ics_storage.get_mut(&fn_id).map(|b| &mut **b)
    }

    /// Read a materialized packed-double array template by template ID.
    #[inline]
    pub fn arr_tmpl_double(&self, tid: u16) -> Option<&[f64]> {
        self.arr_tmpl_doubles.get(&tid).map(|b| &**b)
    }

    /// Read a cached realm `AtomId` for `mod_str_id` (`None` if not yet resolved).
    #[inline]
    pub fn mod_str_atom(&self, sid: usize) -> Option<u32> {
        self.mod_str_atoms.get(sid).copied().and_then(|v| v.checked_sub(1))
    }

    /// Record a resolved realm `AtomId` for `mod_str_id`.
    #[inline]
    pub fn set_mod_str_atom(&mut self, sid: usize, atom: u32) {
        self.mod_str_atoms[sid] = atom.checked_add(1).expect("atom id overflow");
    }
}
