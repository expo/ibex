use super::*;

impl Vm {
    #[inline]
    pub fn current_module(&self) -> Option<&LoadedModule> {
        self.modules.get(self.active_module as usize)
    }

    #[inline]
    pub fn current_module_mut(&mut self) -> Option<&mut LoadedModule> {
        self.modules.get_mut(self.active_module as usize)
    }

    #[cfg(feature = "host-source-text")]
    fn function_source_file(&self, val: Value) -> Option<(&FunctionSourceFile, usize)> {
        let ptr = val.as_ptr().filter(|_| val.is_object())?;
        // SAFETY: only ClosureCell carries a module ID and function index.
        let (module, id) = unsafe {
            let raw = self.heap.ptr_to_raw(ptr);
            if (*(raw as *const CellHeader)).kind() != Some(CellKind::Closure) {
                return None;
            }
            let cl = &*(raw as *const ibex_heap::ClosureCell);
            (cl.module_id as usize, cl.header.extra)
        };
        let files = &self.modules.get(module)?.source_files;
        let index = files.partition_point(|f| u32::from(f.base) <= id);
        let file = files.get(index.checked_sub(1)?)?;
        let index = (id - u32::from(file.base)) as usize;
        (index < file.ranges.len()).then_some((file, index))
    }

    /// @ref LLP 0019.003#6-source-loader — inspect the exact compiled input
    /// without re-opening a possibly changed file or retaining another copy.
    #[cfg(feature = "host-source-text")]
    pub fn module_source_map(&self, initializer: Value) -> Option<(&str, &str)> {
        let (file, 0) = self.function_source_file(initializer)? else { return None };
        let span = file.source_map.as_ref()?;
        Some((&file.text, file.text.get(span.start as usize..span.end as usize)?))
    }

    #[cfg(feature = "host-source-text")]
    pub(crate) fn function_source_text(&self, val: Value) -> Option<String> {
        let (file, index) = self.function_source_file(val)?;
        let span = &file.ranges[index];
        if span.is_empty() {
            return None;
        }
        file.text.get(span.start as usize..span.end as usize).map(str::to_owned)
    }

    /// Load and execute an `.ibc` module's entry function, returning its result `Value`.
    pub fn run_module(&mut self, ibc_bytes: Vec<u8>) -> Result<Value, VmError> {
        self.run_module_once(|vm| vm.run_module_stepped(ibc_bytes))
    }

    /// Run Gate 1 admission checks (`runtime_profile`, `CapabilityResolver`, and
    /// multi-package frozen-`globalThis` rules) on an already header-verified module view.
    fn admit_module_view(
        &self,
        bytes: &[u8],
        view: &ibex_bc::ModuleView<'_>,
    ) -> Result<(), VmError> {
        let manifest = view.cap_manifest();
        let has_caps = manifest.as_ref().is_some_and(|m| !m.capabilities.is_empty());
        let multi_package_caps = if has_caps {
            let mut distinct_pkgs: HashSet<String> = manifest
                .as_ref()
                .unwrap()
                .capabilities
                .iter()
                .map(|(p, _)| p.clone())
                .collect();
            for i in 0..view.header.num_functions {
                let meta = view
                    .function_meta(i)
                    .ok_or_else(|| VmError::Verify(format!("missing meta for fn#{i}")))?;
                if meta.package_str != u32::MAX
                    && let Some(p) = view.string_to_rust(meta.package_str)
                {
                    distinct_pkgs.insert(p);
                }
            }
            distinct_pkgs.len() > 1
        } else {
            false
        };
        self.admit_module_load(bytes, manifest.as_ref(), multi_package_caps)
    }

    /// Decode and execute an `IBXB` v1 multi-chunk bytecode bundle sequentially,
    /// validating every chunk header and Gate 1 admission policy up front, stopping at
    /// the first error, and running a single microtask checkpoint after the final chunk.
    ///
    /// @ref LLP 0001#34-bytecode-isa-and-musttail-dispatch -- IBXB sequential execution
    pub fn run_bundle(&mut self, bytes: &[u8]) -> Result<Value, VmError> {
        let raw_chunks = ibex_bc::decode_ibxb(bytes).map_err(|e| VmError::Verify(e.to_string()))?;
        let mut verified = Vec::with_capacity(raw_chunks.len());
        for chunk in raw_chunks {
            let hv = HeaderVerifiedModule::verify(ModuleBytes::from(chunk))
                .map_err(|e| VmError::Verify(e.to_string()))?;
            self.admit_module_view(hv.bytes(), &hv.view())?;
            verified.push(hv);
        }
        let last_idx = verified.len() - 1;
        let mut result = Value::UNDEFINED;
        for (idx, chunk) in verified.into_iter().enumerate() {
            let checkpoint = idx == last_idx;
            result = self.run_module_once(|vm| {
                vm.run_header_verified_stepped_with(chunk, checkpoint, None, |_| {})
            })?;
        }
        Ok(result)
    }

    /// Run a host module that was verified when this executable was built.
    ///
    /// # Safety
    /// Every function in `ibc_bytes` must have passed `ibex_bc::verify_function`, and the
    /// bytes must be the ones that were checked.
    pub unsafe fn run_preverified_module(&mut self, ibc_bytes: Vec<u8>) -> Result<Value, VmError> {
        self.run_module_once(|vm| {
            vm.run_module_stepped_with(ibc_bytes, true, None, |m| m.preverified = true)
        })
    }

    /// @ref LLP 0019.003#63-script-contexts — the entry argument is
    /// private to this script and its closures. Root it across loading
    /// and verification. The host drains jobs if checkpoint is false.
    #[cfg(feature = "host-source-text")]
    pub fn run_script(
        &mut self,
        ibc_bytes: Vec<u8>,
        checkpoint: bool,
        argument: Value,
    ) -> Result<Value, VmError> {
        self.run_script_bytes(ModuleBytes::from(ibc_bytes), checkpoint, argument)
    }

    /// Execute a script backed by [`ModuleBytes`] (owned or zero-copy external buffer).
    #[cfg(feature = "host-source-text")]
    pub fn run_script_bytes(
        &mut self,
        ibc_bytes: ModuleBytes,
        checkpoint: bool,
        argument: Value,
    ) -> Result<Value, VmError> {
        let root = (!argument.is_undefined()).then(|| self.push_root(argument));
        let result = self.run_module_once(|vm| {
            vm.run_module_bytes_stepped_with(ibc_bytes, checkpoint, root, |_| {})
        });
        if let Some(root) = root {
            self.pop_roots(root);
        }
        result
    }

    /// Execute a Stage-1 header-verified script without re-running `verify_module_header`.
    #[cfg(feature = "host-source-text")]
    pub fn run_header_verified_script_bytes(
        &mut self,
        module: HeaderVerifiedModule,
        checkpoint: bool,
        argument: Value,
    ) -> Result<Value, VmError> {
        let root = (!argument.is_undefined()).then(|| self.push_root(argument));
        let result = self.run_module_once(|vm| {
            vm.run_header_verified_stepped_with(module, checkpoint, root, |_| {})
        });
        if let Some(root) = root {
            self.pop_roots(root);
        }
        result
    }

    /// Execute a [`BgVerifiedModule`] lazily without blocking while seamlessly upgrading the
    /// loaded module to `preverified = true` once background Stage-2 verification finishes.
    #[cfg(feature = "host-source-text")]
    pub fn run_bg_verified_script_bytes(
        &mut self,
        module: BgVerifiedModule,
        checkpoint: bool,
        argument: Value,
    ) -> Result<Value, VmError> {
        let (hv, flag) = module.into_parts();
        let root = (!argument.is_undefined()).then(|| self.push_root(argument));
        let result = self.run_module_once(|vm| {
            vm.run_header_verified_stepped_with(hv, checkpoint, root, |m| {
                if flag.load(std::sync::atomic::Ordering::Acquire) {
                    m.preverified = true;
                    m.verify_cache = VerifyCache::new(0);
                } else {
                    m.bg_verified = Some(flag);
                }
            })
        });
        if let Some(root) = root {
            self.pop_roots(root);
        }
        result
    }

    /// @ref LLP 0019.003#6-source-loader — attach original text before the entry runs,
    /// including when a computed require loads another graph reentrantly.
    #[cfg(feature = "host-source-text")]
    pub fn run_source_module(
        &mut self,
        ibc_bytes: Vec<u8>,
        files: Vec<crate::modules_rt::FunctionSourceFile>,
    ) -> Result<Value, VmError> {
        self.run_module_once(|vm| vm.run_module_stepped_with(ibc_bytes, true, None, |m| m.source_files = files))
    }

    /// Load and execute a pre-verified [`crate::VerifiedModule`]'s entry function,
    /// skipping redundant bytecode verification while enforcing all per-VM admission gates.
    pub fn run_verified_module(&mut self, module: &crate::VerifiedModule) -> Result<Value, VmError> {
        self.run_module_once(|vm| vm.run_verified_module_stepped(module))
    }

    /// Load and execute a pre-verified [`crate::VerifiedModule`] with caller-controlled
    /// microtask checkpointing (pass `checkpoint = false` for JSI hosts that drain microtasks
    /// explicitly via `drainMicrotasks`).
    pub fn run_verified_script(
        &mut self,
        module: &crate::VerifiedModule,
        checkpoint: bool,
    ) -> Result<Value, VmError> {
        self.run_module_once(|vm| vm.run_verified_module_stepped_with(module, checkpoint))
    }
}
