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

    /// True once Stage 2 verification has published `funcs[idx].code`.
    #[inline]
    pub fn is_verified(&self, idx: usize) -> bool {
        self.funcs.get(idx).is_some_and(|f| !f.code.is_null())
    }

    /// Read a function's `flags` without requiring Stage 2 verification first.
    #[inline]
    pub fn function_flags(&self, idx: usize) -> Option<u16> {
        let f = self.funcs.get(idx)?;
        if !f.code.is_null() {
            return Some(f.flags);
        }
        u32::try_from(idx)
            .ok()
            .and_then(|id| self.view().function_flags(id))
    }

    /// Read a function's `num_regs` without requiring Stage 2 verification first.
    #[inline]
    pub fn function_num_regs(&self, idx: usize) -> Option<u16> {
        let f = self.funcs.get(idx)?;
        if !f.code.is_null() {
            return Some(f.num_regs);
        }
        u32::try_from(idx)
            .ok()
            .and_then(|id| self.view().function_num_regs(id))
    }

    /// Read allocated inline-cache slots for `fn_id`, if any have been materialized.
    #[inline]
    pub fn ics(&self, fn_id: u32) -> Option<&[Pic4]> {
        let f = self.funcs.get(fn_id as usize)?;
        if f.ics.is_null() {
            return None;
        }
        let n = f.num_ics as usize;
        if n == 0 {
            return Some(&[]);
        }
        // SAFETY: `f.ics` points to `f.num_ics` live `Pic4` slots in `self.ic_arena`.
        Some(unsafe { core::slice::from_raw_parts(f.ics, n) })
    }

    /// Mutably borrow allocated inline-cache slots for `fn_id`, if materialized.
    #[inline]
    pub fn ics_mut(&mut self, fn_id: u32) -> Option<&mut [Pic4]> {
        let f = self.funcs.get(fn_id as usize)?;
        if f.ics.is_null() {
            return None;
        }
        let n = f.num_ics as usize;
        if n == 0 {
            return Some(&mut []);
        }
        // SAFETY: `f.ics` points to `f.num_ics` live `Pic4` slots in `self.ic_arena`, and
        // `&mut self` guarantees exclusive access to this module's arena.
        Some(unsafe { core::slice::from_raw_parts_mut(f.ics, n) })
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

    /// Snapshot a verified module string entry without cloning `ModuleBytes` for short 1-byte
    /// strings (`<= 256` bytes), falling back to a zero-copy `ModuleBytes` clone otherwise.
    #[inline]
    pub(crate) fn copy_or_ref_string_entry(
        &self,
        mod_str_id: u32,
        short_buf: &mut [u8; 256],
    ) -> ModStrRef {
        let view = self.view();
        let se = view.string_entry(mod_str_id).expect("verified str id");
        if !se.is_two_byte && se.raw.len() <= short_buf.len() {
            short_buf[..se.raw.len()].copy_from_slice(se.raw);
            ModStrRef::Short(se.raw.len())
        } else {
            let off = se.raw.as_ptr() as usize - self.bytes.as_ptr() as usize;
            ModStrRef::Long(self.bytes.clone(), off, off + se.raw.len(), se.is_two_byte)
        }
    }
}

pub(crate) enum ModStrRef {
    Short(usize),
    Long(super::ModuleBytes, usize, usize, bool),
}
