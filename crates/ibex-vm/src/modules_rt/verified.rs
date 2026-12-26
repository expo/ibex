//! Function verification and per-module dispatch metadata.
use super::await_executor;
#[cfg(feature = "jit")]
use super::initializer;
#[cfg(all(not(feature = "jit"), target_arch = "aarch64", any(target_os = "macos", target_os = "ios", target_os = "android")))]
use super::interpreter;
use crate::vm::{Vm, VmError};
use ibex_bc::{ModuleView, verify_function_cached};

impl Vm {
    /// Eagerly verify all functions across every currently loaded module (useful before
    /// capturing a module-warmed `RealmTemplate` so subsequent resets skip verification).
    pub fn verify_all_modules(&mut self) -> Result<(), VmError> {
        for mid in 0..self.modules.len() {
            for fn_id in 0..self.modules[mid].funcs.len() {
                self.ensure_verified_in(mid as u32, fn_id as u32)?;
            }
        }
        Ok(())
    }

    /// Stage 2 lazy verification on first invocation of `fn_id` in the active module.
    pub fn ensure_verified(&mut self, fn_id: u32) -> Result<*const u8, VmError> {
        self.ensure_verified_in(self.active_module, fn_id)
    }

    /// Stage 2 lazy verification on first invocation of `(mod_id, fn_id)`.
    pub fn ensure_verified_in(&mut self, mod_id: u32, fn_id: u32) -> Result<*const u8, VmError> {
        let m = self
            .modules
            .get_mut(mod_id as usize)
            .ok_or_else(|| VmError::Internal(format!("module #{mod_id} not loaded")))?;
        let idx = fn_id as usize;
        if idx >= m.funcs.len() {
            return Err(VmError::Verify(format!("fn_id {fn_id} out of bounds")));
        }
        if !m.funcs[idx].code.is_null() {
            return Ok(m.funcs[idx].code);
        }
        if !m.preverified
            && m.bg_verified
                .as_ref()
                .is_some_and(|flag| flag.load(std::sync::atomic::Ordering::Acquire))
        {
            m.preverified = true;
            m.bg_verified = None;
            m.verify_cache = ibex_bc::VerifyCache::new(0);
        }
        let view = ModuleView { bytes: &m.bytes, header: m.header };
        // @ref LLP 0007.012#2.3 — reuse the complete child proof in this
        // module only. First entry still installs caches and publishes code.
        let checked = m.verify_cache.verified_child(fn_id);
        #[cfg(feature = "jit")]
        let checked = checked
            && (self.jit_compile_hook.is_none()
                || std::env::var_os("IBEX_JIT_NO_CHILD_VERIFY").is_none());
        if !m.preverified && !checked {
            verify_function_cached(&view, fn_id, &mut m.verify_cache)
                .map_err(|e| VmError::Verify(e.to_string()))?;
        }
        let meta = if self.classify_shortcuts {
            view.function_meta(fn_id)
        } else {
            view.function_meta_no_exc(fn_id)
        }
        .ok_or_else(|| VmError::Verify(format!("missing meta for fn#{fn_id}")))?;
        let code = view
            .function_code(&meta)
            .ok_or_else(|| VmError::Verify("code out of bounds".into()))?;
        let ptr = code.as_ptr();
        {
            let f = &mut m.funcs[idx];
            f.num_regs = meta.num_regs;
            f.num_params = meta.num_params;
            f.num_upvalues = meta.num_upvalues;
            f.num_ics = meta.num_ics;
            f.flags = meta.flags;
            if f.ics.is_null() {
                f.ics = m.ic_arena.alloc(meta.num_ics as usize);
            }
        }
        if self.classify_shortcuts {
            let classify = meta.exc_count == 0;
            #[cfg(feature = "jit")]
            let classify = classify && self.jit_compile_hook.is_some();
            if classify && m.funcs[idx].num_ics == 0 {
                await_executor::classify(&mut m.funcs[idx], code);
            }
            #[cfg(feature = "jit")]
            if classify && m.funcs[idx].num_ics != 0 {
                initializer::classify(&mut m.funcs[idx], code, self.heap.max_heap_bytes);
            }
            #[cfg(all(not(feature = "jit"), target_arch = "aarch64"))]
            {
                let f = &mut m.funcs[idx];
                let handlers = meta.exc_count;
                if f.pad0 == 0 {
                    crate::rest_index::classify(f, code, handlers);
                }
                crate::record_diff::classify(f, code, handlers);
                #[cfg(any(target_os = "macos", target_os = "ios", target_os = "android"))]
                if f.pad0 == 0 {
                    interpreter::classify(f, code, &view, classify, fn_id);
                }
            }
            #[cfg(all(not(feature = "jit"), target_arch = "aarch64", target_vendor = "apple"))]
            if meta.exc_count == 0 && m.funcs[idx].pad0 == 0 && m.funcs[idx].aot_fn.is_none() {
                let f = &mut m.funcs[idx];
                if super::limit::limit_guard(f, code) {
                    f.pad0 = super::limit::LIMIT_GUARD;
                } else if let Some((kind, data)) = verified_method(&meta, f, code) {
                    f.pad0 = kind;
                    f.pad1 = data;
                }
            }
        }
        #[cfg(ibex_direct_dispatch)]
        crate::dispatch_map::init_verified_function(m, meta.code_off, meta.code_len);
        m.funcs[idx].code = ptr;
        Ok(ptr)
    }

    /// Populate `fm->code` and `fm->ics` for a compile-time-verified, hash-authenticated AOT function
    /// without re-running full CFG bytecode verification at standalone binary startup.
    pub(crate) fn bind_preverified_aot_func(
        &mut self,
        fn_id: u32,
        aot_fn: crate::abi::IbexAotFn,
    ) -> Result<(), String> {
        let m = self.current_module_mut().ok_or_else(|| "no active module".to_owned())?;
        let idx = fn_id as usize;
        if idx >= m.funcs.len() {
            return Err(format!("fn_id {fn_id} out of bounds"));
        }
        let view = ModuleView { bytes: &m.bytes, header: m.header };
        let meta = view
            .function_meta(fn_id)
            .ok_or_else(|| format!("missing meta for fn#{fn_id}"))?;
        let code =
            view.function_code(&meta).ok_or_else(|| format!("fn#{fn_id} code out of bounds"))?;
        {
            let f = &mut m.funcs[idx];
            f.num_regs = meta.num_regs;
            f.num_params = meta.num_params;
            f.num_upvalues = meta.num_upvalues;
            f.num_ics = meta.num_ics;
            f.flags = meta.flags;
            if f.ics.is_null() {
                f.ics = m.ic_arena.alloc(meta.num_ics as usize);
            }
        }
        // @ref LLP 0037.000#42 — classify verified code, never bind captured values.
        // @ref LLP 0037.000#139 — classify only compiled entries here.
        #[cfg(any(
            all(not(feature = "jit"), target_arch = "aarch64", target_vendor = "apple"),
            ibex_checked_methods,
        ))]
        if meta.exc_count == 0 && m.funcs[idx].pad0 == 0 {
            // @ref LLP 0037.000#45 — the compiled caller needs the same cursor proof.
            if super::limit::limit_guard(&m.funcs[idx], code) {
                m.funcs[idx].pad0 = super::limit::LIMIT_GUARD;
            } else if let Some((kind, data)) = super::leaf::classify(&meta, code)
            {
                m.funcs[idx].pad0 = kind;
                m.funcs[idx].pad1 = data;
            }
        }
        // @ref LLP 0004#rest-forwarding — bind only in a free metadata slot.
        #[cfg(all(not(feature = "jit"), target_arch = "aarch64"))]
        crate::rest_index::bind(&mut m.funcs[idx], code, meta.exc_count);
        // @ref LLP 0037.000#219 — the proof is for this compiled entry.
        // A later host binding clears it before installing the replacement.
        #[cfg(all(feature = "aot-jobs", not(any(feature = "jit", feature = "aot-census"))))]
        {
            let f = &mut m.funcs[idx];
            crate::promise::classify_native_forward(f, code);
            if f.pad0 == 0 && f.num_ics == 0 && meta.exc_count == 0 {
                await_executor::classify(f, code);
                if f.pad0 == await_executor::AWAIT_EXECUTOR {
                    f.pad0 = crate::abi::aot_kind::AOT_AWAIT_EXECUTOR;
                }
            }
        }
        let code_ptr = code.as_ptr();
        #[cfg(ibex_direct_dispatch)]
        crate::dispatch_map::init_verified_function(m, meta.code_off, meta.code_len);
        m.funcs[idx].code = code_ptr;
        m.funcs[idx].aot_fn = Some(aot_fn);
        Ok(())
    }
}

// @ref LLP 0037.000#219 — rest forwarding, captured append and nullish
// scans can also have ordinary interpreter plans. The two formats differ.
#[cfg(all(not(feature = "jit"), target_arch = "aarch64", target_vendor = "apple"))]
fn verified_method(meta: &ibex_bc::FunctionMeta, f: &crate::abi::FuncExecMeta, code: &[u8]) -> Option<(u8, u32)> {
    super::leaf::classify(meta, code)
        .or_else(|| super::append::classify(f, code))
        .or_else(|| super::reverse::classify(f, code))
        .or_else(|| super::nullish::classify(code).map(|plan| (super::nullish::NULLISH_SCAN, plan)))
}

#[cfg(all(test, not(feature = "jit"), target_arch = "aarch64", target_vendor = "apple"))]
impl Vm {
    // Exercise the exact production fallback even when a new interpreter
    // shortcut takes priority. The tests also run normal selection unchanged.
    pub(super) fn select_alternate_methods(&mut self) {
        let m = self.current_module_mut().unwrap();
        let nf = m.num_functions();
        for i in 0..nf {
            let meta = m.function_meta(i).unwrap();
            if meta.exc_count == 0 {
                let code = m.view().function_code(&meta).unwrap();
                if let Some((kind, data)) = verified_method(&meta, &m.funcs[i], code) {
                    m.funcs[i].pad0 = kind;
                    m.funcs[i].pad1 = data;
                }
            }
        }
    }
}
