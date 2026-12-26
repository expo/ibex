//! Pre-verified, immutable `.ibc` module handle (`VerifiedModule`) for zero-copy,
//! once-verified loading across multiple [`Vm`] instances and threads.
//!
//! Constructing a [`VerifiedModule`] runs full header validation, capability manifest
//! decoding, and eager bytecode verification of every function in the module.
//! Loading a [`VerifiedModule`] into a [`Vm`] still enforces every
//! per-VM admission gate (heap poison, re-entrancy, runtime profile bits,
//! `CapabilityResolver::verify_module_load`, and multi-package frozen `globalThis`),
//! shares the immutable `Arc` bytecode/metadata/constant tables, and skips redundant
//! bytecode verification when functions execute.

use crate::abi::{ArrTmplEntry, ObjTmplEntry};
use crate::modules_rt::{LoadedModule, ModuleBytes};
use crate::vm::{Vm, VmError};
use ibex_bc::{CapManifest, IbcHeader, VerifyCache, verify_module_all};
use std::collections::{HashMap, HashSet};
use std::fmt;
use std::sync::Arc;

struct VerifiedModuleInner {
    bytes: ModuleBytes,
    header: IbcHeader,
    cap_manifest: Option<CapManifest>,
    declared_caps: HashSet<(String, String)>,
    multi_package_caps: bool,
    consts: Arc<[f64]>,
    entry_func: u32,
}

/// Immutable, eagerly verified `.ibc` module ready to load into any number of
/// [`Vm`] instances across threads without repeating bytecode verification.
///
/// Cloning is O(1) (`Arc` refcount bump).
#[derive(Clone)]
pub struct VerifiedModule {
    inner: Arc<VerifiedModuleInner>,
}

const _: fn() = || {
    fn assert_send_sync<T: Send + Sync>() {}
    assert_send_sync::<VerifiedModule>();
};

impl fmt::Debug for VerifiedModule {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("VerifiedModule")
            .field("bytes_len", &self.inner.bytes.len())
            .field("num_functions", &(self.inner.header.num_functions as usize))
            .field("entry_func", &self.inner.entry_func)
            .field("declared_caps", &self.inner.declared_caps.len())
            .finish()
    }
}

impl VerifiedModule {
    /// Validate header, capability manifest, metadata tables, and eagerly verify
    /// every function in `ibc_bytes`.
    pub fn from_bytes(ibc_bytes: impl Into<Arc<[u8]>>) -> Result<Self, VmError> {
        Self::load(ModuleBytes::from(ibc_bytes.into()), true)
    }

    /// Validate header, capability manifest, metadata tables, and eagerly verify
    /// every function in a [`ModuleBytes`] buffer (owned or zero-copy external).
    pub fn from_module_bytes(bytes: ModuleBytes) -> Result<Self, VmError> {
        Self::load(bytes, true)
    }

    /// Eagerly verify every function in an already Stage-1 header-verified module without
    /// re-running `verify_module_header`.
    pub fn from_header_verified(
        module: crate::modules_rt::HeaderVerifiedModule,
    ) -> Result<Self, VmError> {
        Self::load_header_verified(module, true)
    }

    /// Prepare a module that was verified when this executable was built.
    ///
    /// # Safety
    /// Every function in `ibc_bytes` must have passed `ibex_bc::verify_function`, and the
    /// bytes must be the ones that were checked.
    pub unsafe fn from_preverified_bytes(ibc_bytes: impl Into<Arc<[u8]>>) -> Result<Self, VmError> {
        Self::load(ModuleBytes::from(ibc_bytes.into()), false)
    }

    fn load(bytes: ModuleBytes, verify: bool) -> Result<Self, VmError> {
        let hv = crate::modules_rt::HeaderVerifiedModule::verify(bytes)
            .map_err(|e| VmError::Verify(e.to_string()))?;
        Self::load_header_verified(hv, verify)
    }

    fn load_header_verified(
        module: crate::modules_rt::HeaderVerifiedModule,
        verify: bool,
    ) -> Result<Self, VmError> {
        let (bytes, header) = module.into_parts();
        let view = ibex_bc::ModuleView { bytes: &bytes, header };
        let cap_manifest = view.cap_manifest();
        let mut declared_caps = HashSet::new();
        if let Some(m) = cap_manifest.as_ref() {
            for (pkg, cap) in &m.capabilities {
                declared_caps.insert((pkg.clone(), cap.clone()));
            }
        }
        let nf = view.header.num_functions as usize;
        let nc = view.header.num_consts as usize;
        let entry_func = view.header.entry_func;
        if (entry_func as usize) >= nf {
            return Err(VmError::Verify(format!(
                "entry_func {entry_func} out of bounds (num_functions={nf})"
            )));
        }

        let mut consts = Vec::with_capacity(nc);
        for i in 0..nc {
            consts.push(view.const_f64(i as u16).unwrap_or(f64::NAN));
        }
        let consts: Arc<[f64]> = Arc::from(consts.into_boxed_slice());

        let check_pkgs = !declared_caps.is_empty();
        let mut distinct_pkgs: HashSet<String> = if check_pkgs {
            declared_caps.iter().map(|(p, _)| p.clone()).collect()
        } else {
            HashSet::new()
        };
        if verify {
            verify_module_all(&view).map_err(|e| VmError::Verify(e.to_string()))?;
            if check_pkgs {
                for i in 0..nf {
                    let meta = view
                        .function_meta_no_exc(i as u32)
                        .ok_or_else(|| VmError::Verify(format!("missing meta for fn#{i}")))?;
                    if meta.package_str != u32::MAX
                        && let Some(p) = view.string_to_rust(meta.package_str)
                    {
                        distinct_pkgs.insert(p);
                    }
                }
            }
        } else {
            for i in 0..nf {
                let meta = view
                    .function_meta_no_exc(i as u32)
                    .ok_or_else(|| VmError::Verify(format!("missing meta for fn#{i}")))?;
                if check_pkgs
                    && meta.package_str != u32::MAX
                    && let Some(p) = view.string_to_rust(meta.package_str)
                {
                    distinct_pkgs.insert(p);
                }
                if view.function_code(&meta).is_none() {
                    return Err(VmError::Verify(format!("fn#{i} code out of bounds")));
                }
            }
        }

        let header = view.header;
        let multi_package_caps = check_pkgs && distinct_pkgs.len() > 1;
        Ok(Self {
            inner: Arc::new(VerifiedModuleInner {
                bytes,
                header,
                cap_manifest,
                declared_caps,
                multi_package_caps,
                consts,
                entry_func,
            }),
        })
    }

    /// Raw verified `.ibc` bytes.
    #[inline]
    pub fn bytes(&self) -> &[u8] {
        &self.inner.bytes
    }

    /// Parsed capability manifest (if present in the `.ibc` metadata section).
    #[inline]
    pub fn cap_manifest(&self) -> Option<&CapManifest> {
        self.inner.cap_manifest.as_ref()
    }

    /// Number of functions in this module.
    #[inline]
    pub fn num_functions(&self) -> usize {
        self.inner.header.num_functions as usize
    }

    /// Entry function index.
    #[inline]
    pub fn entry_func(&self) -> u32 {
        self.inner.entry_func
    }
}

impl Vm {
    /// Load a pre-verified [`VerifiedModule`] into this `Vm`, enforcing all per-VM
    /// admission gates without repeating bytecode verification.
    pub fn load_verified_module(&mut self, module: &VerifiedModule) -> Result<(), VmError> {
        self.load_verified_module_id(module).map(|_| ())
    }

    /// Append a pre-verified [`VerifiedModule`], activate it, and return its stable `module_id`.
    pub fn load_verified_module_id(&mut self, module: &VerifiedModule) -> Result<u32, VmError> {
        let inner = &module.inner;
        self.admit_module_load(
            &inner.bytes,
            inner.cap_manifest.as_ref(),
            inner.multi_package_caps,
        )?;

        #[cfg(feature = "jit")]
        let nf = inner.header.num_functions as usize;
        let ns = inner.header.num_strings as usize;
        let no = inner.header.num_obj_tmpls as usize;
        let na = inner.header.num_arr_tmpls as usize;
        let view = ibex_bc::ModuleView {
            bytes: &inner.bytes,
            header: inner.header,
        };
        let mut ignored_pkgs = HashSet::new();
        let funcs = Self::build_func_exec_metas_from_view(&view, false, &mut ignored_pkgs)?;
        let mod_id = self.install_loaded_module(
            LoadedModule {
                #[cfg(ibex_direct_dispatch)]
                dispatch_map: Default::default(),
                #[cfg(feature = "host-source-text")]
                source_files: Vec::new(),
                bytes: inner.bytes.clone(),
                header: inner.header,
                funcs,
                ic_arena: crate::modules_rt::ic_arena::IcArena::default(),
                consts: Arc::clone(&inner.consts),
                // SAFETY: all-zero `u32`, `ObjTmplEntry`, and `ArrTmplEntry` match `Default`.
                mod_str_atoms: unsafe {
                    crate::modules_rt::ic_arena::alloc_zeroed_boxed_slice::<u32>(ns)
                },
                obj_tmpls: unsafe {
                    crate::modules_rt::ic_arena::alloc_zeroed_boxed_slice::<ObjTmplEntry>(no)
                },
                arr_tmpls: unsafe {
                    crate::modules_rt::ic_arena::alloc_zeroed_boxed_slice::<ArrTmplEntry>(na)
                },
                arr_tmpl_doubles: HashMap::new(),
                verify_cache: VerifyCache::new(0),
                preverified: true,
                bg_verified: None,
                #[cfg(feature = "aot-turns")]
                turn_image: Default::default(),
                entry_func: inner.entry_func,
                declared_caps: inner.declared_caps.clone(),
                #[cfg(feature = "jit")]
                jit_fns: vec![None; nf].into_boxed_slice(),
                #[cfg(feature = "jit")]
                jit_hotness: vec![self.jit_hotness_threshold.max(1); nf].into_boxed_slice(),
                #[cfg(feature = "jit")]
                jit_evictions: vec![0u8; nf].into_boxed_slice(),
                #[cfg(feature = "jit")]
                jit_despec_pcs: vec![Vec::new(); nf].into_boxed_slice(),
                #[cfg(feature = "jit")]
                jit_param_poly2: vec![Vec::new(); nf].into_boxed_slice(),
                #[cfg(feature = "jit")]
                jit_osr_fns: Vec::new(),
                native_reads: None,
                #[cfg(feature = "jit")]
                batch_sample: Default::default(),
                #[cfg(feature = "jit")]
                jit_loops: None,
                #[cfg(feature = "ssa-abi")]
                edit_rows: None,
            },
            ns,
        );
        Ok(mod_id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::modules_rt::{CapabilityResolver, RuntimeProfile};
    use crate::vm::{RunOutcome, VmConfig};
    use ibex_bc::{Emitter, FuncBuild, ModuleBuilder, Opcode};
    use ibex_value::Value;

    struct AllowAllResolver;
    impl CapabilityResolver for AllowAllResolver {
        fn allows(&self, _pkg: &str, _cap: &str) -> bool {
            true
        }
        fn resolve(&mut self, _vm: &mut Vm, _pkg: &str, _cap: &str) -> Result<Value, Value> {
            Ok(Value::UNDEFINED)
        }
    }

    fn build_two_fn_module() -> Vec<u8> {
        let mut mb = ModuleBuilder::new();
        let helper_name = mb.intern_string("helper");
        let main_name = mb.intern_string("main");

        // fn#0: helper() -> 42
        let mut e0 = Emitter::new();
        e0.emit_u8_i32(Opcode::LoadI32, 0, 42);
        e0.emit_u8(Opcode::Ret, 0);
        let helper_id = mb.add_function(FuncBuild {
            name_str: helper_name,
            num_regs: 2,
            num_params: 0,
            num_ics: 0,
            num_upvalues: 0,
            flags: 0,
            code: e0.finish(),
            handlers: vec![],
        });

        // fn#1: main() -> helper()
        let mut e1 = Emitter::new();
        e1.emit_u8_u16_u8(Opcode::NewClosure, 0, helper_id, 0);
        e1.emit_u8_u8_u8(Opcode::Call, 1, 0, 0);
        e1.emit_u8(Opcode::Ret, 1);
        let main_id = mb.add_function(FuncBuild {
            name_str: main_name,
            num_regs: 3,
            num_params: 0,
            num_ics: 0,
            num_upvalues: 0,
            flags: 0,
            code: e1.finish(),
            handlers: vec![],
        });
        mb.set_entry(main_id as u32);
        mb.finish()
    }

    #[test]
    fn verified_module_runs_across_vms_and_threads() {
        let raw = build_two_fn_module();
        let verified = VerifiedModule::from_bytes(raw.clone()).expect("verify module");
        assert_eq!(verified.bytes(), raw.as_slice());
        assert_eq!(verified.num_functions(), 2);
        assert_eq!(verified.entry_func(), 1);

        // Verify sequential module IDs returned by `load_verified_module_id`.
        let mut id_vm = Vm::new(VmConfig::default()).expect("vm");
        assert_eq!(id_vm.load_verified_module_id(&verified).expect("id0"), 0);
        assert_eq!(id_vm.load_verified_module_id(&verified).expect("id1"), 1);
        assert_eq!(id_vm.modules.len(), 2);

        let handles: Vec<_> = (0..4)
            .map(|_| {
                let vm_mod = verified.clone();
                std::thread::spawn(move || {
                    let mut vm = Vm::new(VmConfig::default()).expect("vm");
                    for _ in 0..3 {
                        let out = vm.run_verified_module(&vm_mod).expect("run verified");
                        assert_eq!(out.as_f64(), Some(42.0));
                    }
                    assert!(vm.modules.iter().all(|m| m.preverified));
                })
            })
            .collect();
        for h in handles {
            h.join().expect("thread join");
        }
    }

    #[test]
    fn verified_module_stepped_fuel_pause_and_resume() {
        // Tight loop summing 0..5000 = 12_497_500 with a small initial fuel grant.
        let mut mb = ModuleBuilder::new();
        let name = mb.intern_string("sum");
        let mut e = Emitter::new();
        e.emit_u8(Opcode::LoadZero, 0);
        e.emit_u8(Opcode::LoadZero, 1);
        e.emit_u8_i32(Opcode::LoadI32, 2, 5_000);
        let top = e.pos();
        e.emit_u8_u8_u8(Opcode::AddN, 0, 0, 1);
        let (inc_start, inc_patch) = e.emit_jcond2(Opcode::IncAndJLessN, 1, 2);
        e.patch_i16(inc_start, inc_patch, top);
        e.emit_u8(Opcode::Ret, 0);
        let fid = mb.add_function(FuncBuild {
            name_str: name,
            num_regs: 4,
            num_params: 0,
            num_ics: 0,
            num_upvalues: 0,
            flags: 0,
            code: e.finish(),
            handlers: vec![],
        });
        mb.set_entry(fid as u32);
        let verified = VerifiedModule::from_bytes(mb.finish()).expect("verify");

        let mut vm = Vm::new(VmConfig {
            fuel_budget: 200,
            ..VmConfig::default()
        })
        .expect("vm");
        let mut outcome = vm
            .run_verified_module_stepped(&verified)
            .expect("stepped start");
        assert!(
            matches!(outcome, RunOutcome::OutOfFuel),
            "expected initial pause, got {outcome:?}"
        );
        let mut pauses = 1usize;
        while matches!(outcome, RunOutcome::OutOfFuel) {
            outcome = vm.resume_with_fuel(2_000).expect("resume");
            pauses += 1;
        }
        assert!(pauses >= 2);
        match outcome {
            RunOutcome::Completed(v) => assert_eq!(v.as_f64(), Some(12_497_500.0)),
            other => panic!("expected Completed, got {other:?}"),
        }
    }

    // @ref LLP 0007.012#2.3 — a demand summary alone cannot authorize entry.
    #[test]
    fn child_verification_is_module_local_and_keeps_first_entry_checks() {
        let mut mb = ModuleBuilder::new();
        let name_str = mb.intern_string("capture");
        let function = |code, num_upvalues| FuncBuild {
            name_str,
            num_regs: 2,
            num_params: 0,
            num_ics: 1,
            num_upvalues,
            flags: 0,
            code,
            handlers: vec![],
        };
        let mut leaf = Emitter::new();
        leaf.emit_u8_u8(Opcode::GetUpval, 0, 0);
        leaf.emit_u8_u8(Opcode::LoadCell, 1, 0);
        leaf.emit_u8(Opcode::Ret, 1);
        let child = mb.add_function(function(leaf.finish(), 1));
        let mut inner = Emitter::new();
        inner.emit_u8_u16_u8(Opcode::NewClosure, 0, child, 1);
        inner.emit_u8(Opcode::Ret, 0); // Missing SetClosureUpval.
        let parent = mb.add_function(function(inner.finish(), 1));
        let mut outer = Emitter::new();
        outer.emit_u8_u16_u8(Opcode::NewClosure, 0, parent, 1);
        outer.emit_u8(Opcode::Ret, 0);
        let entry = u32::from(mb.add_function(function(outer.finish(), 0)));
        mb.set_entry(entry);
        let bytes = mb.finish();
        let mut vm = Vm::new(VmConfig::default()).unwrap();
        let a = vm.load_module_id(bytes.clone()).unwrap();
        let b = vm.load_module_id(bytes).unwrap();
        let child = u32::from(child);
        let parent = u32::from(parent);
        vm.ensure_verified_in(a, entry).unwrap();
        let m = &vm.modules[a as usize];
        assert!(m.verify_cache.verified_child(child));
        assert!(!m.verify_cache.verified_child(parent));
        assert!(!vm.modules[b as usize].verify_cache.verified_child(child));
        assert!(m.funcs[child as usize].code.is_null());
        assert!(m.funcs[child as usize].ics.is_null());
        let code = vm.ensure_verified_in(a, child).unwrap();
        assert!(!code.is_null());
        assert_eq!(code, vm.ensure_verified_in(a, child).unwrap());
        assert!(!vm.modules[a as usize].funcs[child as usize].ics.is_null());
        #[cfg(not(feature = "jit"))]
        assert!(vm.modules[a as usize].verify_cache.verified_child(child));
        let err = vm.ensure_verified_in(a, parent).unwrap_err();
        assert!(matches!(err, VmError::Verify(s) if s.contains("inst.closure_uninit")));
        assert!(vm.modules[a as usize].funcs[parent as usize].code.is_null());
    }

    #[test]
    fn lazy_and_eager_verification_reuse_only_complete_child_checks() {
        let mut mb = ModuleBuilder::new();
        let name_str = mb.intern_string("nested");
        let function = |code, num_upvalues| FuncBuild {
            name_str,
            num_regs: 2,
            num_params: 0,
            num_ics: 0,
            num_upvalues,
            flags: 0,
            code,
            handlers: vec![],
        };
        let mut body = Emitter::new();
        body.emit_u8_u8(Opcode::GetUpval, 0, 0);
        body.emit_u8_u8(Opcode::LoadCell, 1, 0);
        body.emit_u8(Opcode::Ret, 1);
        // Only the middle function owes a cell to its child. Its missing
        // initialization must still be diagnosed when we enter it.
        let wrapper = |child, captures| {
            let mut body = Emitter::new();
            body.emit_u8_u16_u8(Opcode::NewClosure, 0, child, 1);
            body.emit_u8(Opcode::Ret, 0);
            function(body.finish(), captures)
        };
        // Parent first, so the eager walk also has both kinds of cached result.
        let root = u32::from(mb.add_function(wrapper(1, 0)));
        let middle = mb.add_function(wrapper(2, 1));
        let leaf = mb.add_function(function(body.finish(), 1));
        mb.set_entry(root);
        let bytes = mb.finish();
        let err = VerifiedModule::from_bytes(bytes.as_slice()).unwrap_err();
        assert!(err.to_string().contains("inst.closure_uninit"), "{err}");

        let mut vm = Vm::new(VmConfig::default()).unwrap();
        let module = vm.load_module_id(bytes).unwrap();
        vm.ensure_verified_in(module, root).unwrap();
        let loaded = &vm.modules[module as usize];
        assert!(loaded.verify_cache.verified_child(leaf.into()));
        assert!(!loaded.is_verified(leaf as usize));
        assert!(!loaded.verify_cache.verified_child(middle.into()));

        let code = vm.ensure_verified_in(module, leaf.into()).unwrap();
        let loaded = &vm.modules[module as usize];
        // Rechecking as a root would replace the completed child entry.
        assert!(loaded.verify_cache.verified_child(leaf.into()));
        assert!(loaded.is_verified(leaf as usize));
        assert!(!code.is_null());
        assert!(!loaded.funcs[leaf as usize].ics.is_null());
        let err = vm.ensure_verified_in(module, middle.into()).unwrap_err();
        assert!(err.to_string().contains("inst.closure_uninit"), "{err}");
    }

    #[test]
    fn verified_module_rejects_invalid_non_entry_function_eagerly() {
        // Entry function is valid, but fn#0 contains an out-of-bounds register write.
        let mut mb = ModuleBuilder::new();
        let bad_name = mb.intern_string("bad");
        let main_name = mb.intern_string("main");

        let mut e_bad = Emitter::new();
        e_bad.emit_u8(Opcode::LoadZero, 99); // exceeds num_regs = 2
        e_bad.emit_u8(Opcode::Ret, 0);
        mb.add_function(FuncBuild {
            name_str: bad_name,
            num_regs: 2,
            num_params: 0,
            num_ics: 0,
            num_upvalues: 0,
            flags: 0,
            code: e_bad.finish(),
            handlers: vec![],
        });

        let mut e_main = Emitter::new();
        e_main.emit_u8_i32(Opcode::LoadI32, 0, 7);
        e_main.emit_u8(Opcode::Ret, 0);
        let main_id = mb.add_function(FuncBuild {
            name_str: main_name,
            num_regs: 2,
            num_params: 0,
            num_ics: 0,
            num_upvalues: 0,
            flags: 0,
            code: e_main.finish(),
            handlers: vec![],
        });
        mb.set_entry(main_id as u32);

        let err = VerifiedModule::from_bytes(mb.finish()).expect_err("must reject invalid fn#0");
        assert!(
            matches!(err, VmError::Verify(_)),
            "unexpected error: {err:?}"
        );
        assert!(
            VerifiedModule::from_bytes(vec![0u8; 4]).is_err(),
            "must reject truncated header"
        );
    }

    #[test]
    fn verified_module_enforces_per_vm_admission_gates() {
        let mut mb = ModuleBuilder::new();
        let main_name = mb.intern_string("main");
        let mut e = Emitter::new();
        e.emit_u8_i32(Opcode::LoadI32, 0, 1);
        e.emit_u8(Opcode::Ret, 0);
        let main_id = mb.add_function(FuncBuild {
            name_str: main_name,
            num_regs: 2,
            num_params: 0,
            num_ics: 0,
            num_upvalues: 0,
            flags: 0,
            code: e.finish(),
            handlers: vec![],
        });
        mb.set_entry(main_id as u32);
        mb.set_cap_manifest(CapManifest {
            required_profiles: ibex_bc::PROFILE_INTL,
            capabilities: vec![("app".into(), "demo:cap".into())],
        });
        let verified = VerifiedModule::from_bytes(mb.finish()).expect("verify module");
        assert!(verified.cap_manifest().is_some());

        // 1. Missing runtime profile must be rejected even with an accepting resolver,
        // leaving module state untouched.
        let mut vm_no_profile = Vm::new(VmConfig::default()).expect("vm");
        vm_no_profile.set_runtime_profile(RuntimeProfile::CORE);
        vm_no_profile.set_cap_resolver(Box::new(AllowAllResolver));
        let err = vm_no_profile
            .load_verified_module(&verified)
            .expect_err("missing profile");
        assert!(
            matches!(&err, VmError::Verify(msg) if msg.contains("missing runtime profile")),
            "expected missing profile error, got {err:?}"
        );
        assert!(vm_no_profile.modules.is_empty());

        // 2. Matching profile but no CapabilityResolver must be rejected cleanly.
        let mut vm_no_res = Vm::new(VmConfig::default()).expect("vm");
        vm_no_res.set_runtime_profile(RuntimeProfile::new(ibex_bc::PROFILE_INTL));
        let err = vm_no_res
            .load_verified_module(&verified)
            .expect_err("missing resolver");
        assert!(
            matches!(&err, VmError::Verify(msg) if msg.contains("no capability resolver")),
            "expected missing resolver error, got {err:?}"
        );
        assert!(vm_no_res.modules.is_empty());

        // 3. Denying CapabilityResolver::verify_module_load must be rejected cleanly.
        struct DenyResolver;
        impl CapabilityResolver for DenyResolver {
            fn allows(&self, _pkg: &str, _cap: &str) -> bool {
                false
            }
            fn resolve(&mut self, vm: &mut Vm, _pkg: &str, _cap: &str) -> Result<Value, Value> {
                Err(vm.make_type_error("denied"))
            }
            fn verify_module_load(
                &self,
                _bytes: &[u8],
                _manifest: Option<&CapManifest>,
            ) -> Result<(), String> {
                Err("policy denied".into())
            }
        }
        vm_no_res.set_cap_resolver(Box::new(DenyResolver));
        let err = vm_no_res
            .load_verified_module(&verified)
            .expect_err("resolver denied");
        assert!(matches!(err, VmError::Verify(msg) if msg.contains("policy denied")));
        assert!(vm_no_res.modules.is_empty());

        // 4. Multi-package capability bundle must require frozen globalThis.
        let mut mp = ModuleBuilder::new();
        let pkg_a = mp.intern_string("pkg_a");
        let pkg_b = mp.intern_string("pkg_b");
        let fn_a = mp.intern_string("a");
        let fn_b = mp.intern_string("b");
        let mut ea = Emitter::new();
        ea.emit_u8_i32(Opcode::LoadI32, 0, 1);
        ea.emit_u8(Opcode::Ret, 0);
        let id_a = mp.add_function(FuncBuild {
            name_str: fn_a,
            num_regs: 2,
            num_params: 0,
            num_ics: 0,
            num_upvalues: 0,
            flags: 0,
            code: ea.finish(),
            handlers: vec![],
        });
        mp.set_func_package_str(id_a, pkg_a);
        let mut eb = Emitter::new();
        eb.emit_u8_i32(Opcode::LoadI32, 0, 2);
        eb.emit_u8(Opcode::Ret, 0);
        let id_b = mp.add_function(FuncBuild {
            name_str: fn_b,
            num_regs: 2,
            num_params: 0,
            num_ics: 0,
            num_upvalues: 0,
            flags: 0,
            code: eb.finish(),
            handlers: vec![],
        });
        mp.set_func_package_str(id_b, pkg_b);
        mp.set_entry(id_a as u32);
        mp.set_cap_manifest(CapManifest {
            required_profiles: 0,
            capabilities: vec![("pkg_a".into(), "demo:cap".into())],
        });
        let mp_verified = VerifiedModule::from_bytes(mp.finish()).expect("verify multi-pkg");

        let mut vm_unfrozen = Vm::new(VmConfig {
            lockdown: false,
            ..VmConfig::default()
        })
        .expect("vm");
        vm_unfrozen.set_cap_resolver(Box::new(AllowAllResolver));
        let err = vm_unfrozen
            .load_verified_module(&mp_verified)
            .expect_err("unfrozen globalThis must fail");
        assert!(
            matches!(&err, VmError::Verify(msg) if msg.contains("frozen globalThis")),
            "expected frozen globalThis error, got {err:?}"
        );
        assert!(vm_unfrozen.modules.is_empty());

        vm_unfrozen.lockdown_intrinsics_with_options(true);
        assert!(vm_unfrozen.load_verified_module(&mp_verified).is_ok());

        // 5. Poisoned heap must fail closed with OutOfMemory without pushing a module.
        let mut vm_poison = Vm::new(VmConfig::default()).expect("vm");
        vm_poison.heap.poison();
        let plain = VerifiedModule::from_bytes(build_two_fn_module()).expect("verify");
        let err = vm_poison
            .load_verified_module(&plain)
            .expect_err("poisoned heap must reject");
        assert!(matches!(err, VmError::OutOfMemory));
        assert!(vm_poison.modules.is_empty());
    }

    #[test]
    fn verified_module_preserves_preverified_across_realm_template_reset() {
        // Module where fn#0 is uncalled at template-capture time, then invoked across repeated resets.
        let mut mb = ModuleBuilder::new();
        let helper_name = mb.intern_string("helper");
        let main_name = mb.intern_string("main");

        let mut e0 = Emitter::new();
        e0.emit_u8_i32(Opcode::LoadI32, 0, 99);
        e0.emit_u8(Opcode::Ret, 0);
        let helper_id = mb.add_function(FuncBuild {
            name_str: helper_name,
            num_regs: 2,
            num_params: 0,
            num_ics: 0,
            num_upvalues: 0,
            flags: 0,
            code: e0.finish(),
            handlers: vec![],
        });

        // main returns closure for helper without calling it yet.
        let mut e1 = Emitter::new();
        e1.emit_u8_u16_u8(Opcode::NewClosure, 0, helper_id, 0);
        e1.emit_u8(Opcode::Ret, 0);
        let main_id = mb.add_function(FuncBuild {
            name_str: main_name,
            num_regs: 2,
            num_params: 0,
            num_ics: 0,
            num_upvalues: 0,
            flags: 0,
            code: e1.finish(),
            handlers: vec![],
        });
        mb.set_entry(main_id as u32);

        let verified = VerifiedModule::from_bytes(mb.finish()).expect("verify");
        let mut vm = Vm::new(VmConfig::default()).expect("vm");
        let closure = vm.run_verified_module(&verified).expect("run");
        let tmpl = vm
            .capture_realm_template_with_root(closure)
            .expect("capture");

        let (mut vm2, mut root) =
            Vm::from_template_with_caps(&tmpl, VmConfig::default(), Vec::new()).expect("restore");
        for _ in 0..4 {
            assert!(vm2.modules[0].preverified);
            let res = vm2.call_value(root, Value::UNDEFINED, &[]).expect("call");
            assert_eq!(res.as_f64(), Some(99.0));
            root = vm2
                .reset_from_template_with_root(&tmpl)
                .expect("warm reset");
        }
    }

    #[test]
    fn run_verified_script_controls_microtask_checkpoint() {
        let src = r#"
            globalThis.__ran = 0;
            Promise.resolve().then(() => { globalThis.__ran = 1; });
            42;
        "#;
        let ibc = ibex_compile::compile_source(
            src,
            &ibex_compile::CompileOptions {
                is_script: true,
                ..ibex_compile::CompileOptions::default()
            },
        )
        .expect("compile script");
        let verified = VerifiedModule::from_bytes(ibc).expect("verify");

        // checkpoint = false returns before draining microtasks.
        let mut vm_defer = Vm::new(VmConfig {
            lockdown: false,
            ..VmConfig::default()
        })
        .expect("vm");
        let out = vm_defer
            .run_verified_script(&verified, false)
            .expect("run script without checkpoint");
        assert_eq!(out.as_f64(), Some(42.0));
        let a_ran = vm_defer.roots.atoms.intern("__ran");
        let g = Value::from_object(vm_defer.roots.intrinsics.global_obj);
        assert_eq!(
            crate::object::get_prop_by_atom(&mut vm_defer, g, a_ran).as_f64(),
            Some(0.0)
        );
        vm_defer.drain_microtasks().expect("drain microtasks");
        let g = Value::from_object(vm_defer.roots.intrinsics.global_obj);
        assert_eq!(
            crate::object::get_prop_by_atom(&mut vm_defer, g, a_ran).as_f64(),
            Some(1.0)
        );

        // checkpoint = true drains microtasks before returning.
        let mut vm_drain = Vm::new(VmConfig {
            lockdown: false,
            ..VmConfig::default()
        })
        .expect("vm");
        let out2 = vm_drain
            .run_verified_script(&verified, true)
            .expect("run script with checkpoint");
        assert_eq!(out2.as_f64(), Some(42.0));
        let a_ran2 = vm_drain.roots.atoms.intern("__ran");
        let g2 = Value::from_object(vm_drain.roots.intrinsics.global_obj);
        assert_eq!(
            crate::object::get_prop_by_atom(&mut vm_drain, g2, a_ran2).as_f64(),
            Some(1.0)
        );
    }

    #[test]
    fn header_verified_module_loads_runs_and_rejects_corrupt_bytes() {
        let src_a = "globalThis.__hv = 10; 10;";
        let src_b = "globalThis.__hv += 32; globalThis.__hv;";
        let opts = ibex_compile::CompileOptions {
            is_script: true,
            ..ibex_compile::CompileOptions::default()
        };
        let ibc_a = ibex_compile::compile_source(src_a, &opts).expect("compile a");
        let ibc_b = ibex_compile::compile_source(src_b, &opts).expect("compile b");

        // HeaderVerifiedModule -> VerifiedModule::from_header_verified roundtrip.
        let hv_a = crate::modules_rt::HeaderVerifiedModule::verify(ModuleBytes::from(
            Arc::<[u8]>::from(ibc_a.clone()),
        ))
        .expect("header verify a");
        let vm_verified = VerifiedModule::from_header_verified(hv_a).expect("verified module");
        let mut vm = Vm::new(VmConfig {
            lockdown: false,
            ..VmConfig::default()
        })
        .expect("vm");
        assert_eq!(
            vm.run_verified_script(&vm_verified, true)
                .expect("run verified")
                .as_f64(),
            Some(10.0)
        );

        // HeaderVerifiedModule -> Vm::run_header_verified_stepped_with.
        let hv_b = crate::modules_rt::HeaderVerifiedModule::verify(ModuleBytes::from(
            Arc::<[u8]>::from(ibc_b.clone()),
        ))
        .expect("header verify b");
        assert_eq!(
            vm.run_module_once(|vm| vm.run_header_verified_stepped_with(hv_b, true, None, |_| {}))
                .expect("run header verified")
                .as_f64(),
            Some(42.0)
        );

        // Multi-chunk IBXB via Vm::run_bundle validates each chunk once and runs in order.
        let bundle =
            ibex_bc::bundle::encode_ibxb(&[ibc_a.as_slice(), ibc_b.as_slice()]).expect("ibxb");
        let mut vm2 = Vm::new(VmConfig {
            lockdown: false,
            ..VmConfig::default()
        })
        .expect("vm2");
        assert_eq!(
            vm2.run_bundle(&bundle).expect("run_bundle").as_f64(),
            Some(42.0)
        );

        // Corrupt bytes fail HeaderVerifiedModule::verify cleanly.
        let err = crate::modules_rt::HeaderVerifiedModule::verify(ModuleBytes::from(
            Arc::<[u8]>::from(vec![0u8; 16]),
        ));
        assert!(err.is_err());
    }

    #[test]
    fn lazy_func_exec_meta_preserves_flags_before_verification() {
        let src = r#"
            class Base { constructor(x) { this.x = x; } }
            class Sub extends Base { constructor(x) { super(x + 1); } }
            async function af() { return 1; }
            function* gf() { yield 2; }
            async function* agf() { yield 3; }
            function add(a, b) { return a + b; }
            const boundAdd = add.bind(null, 10);
            const AsyncFunctionProto = Object.getPrototypeOf(async function(){});
            const GeneratorFunctionProto = Object.getPrototypeOf(function*(){});
            const AsyncGeneratorFunctionProto = Object.getPrototypeOf(async function*(){});
            let ctorThrew = false;
            try { Base(1); } catch (e) { ctorThrew = e instanceof TypeError; }
            const sub = new Sub(41);
            const sum = boundAdd(32);
            globalThis.__lazy_res = [
                ctorThrew,
                Object.getPrototypeOf(af) === AsyncFunctionProto,
                Object.getPrototypeOf(gf) === GeneratorFunctionProto,
                Object.getPrototypeOf(agf) === AsyncGeneratorFunctionProto,
                sub.x === 42,
                sum === 42,
                typeof af.prototype === "undefined",
                typeof gf.prototype === "object",
            ].join(",");
        "#;
        let ibc = ibex_compile::compile_source(
            src,
            &ibex_compile::CompileOptions {
                is_script: true,
                ..Default::default()
            },
        )
        .expect("compile");
        let mut vm = Vm::new(VmConfig {
            lockdown: false,
            ..Default::default()
        })
        .expect("vm");
        let mid = vm.load_module_id(ibc).expect("load");
        // All functions remain unverified and zeroed immediately after load.
        assert!(vm.modules[mid as usize].funcs.iter().all(|f| f.code.is_null() && f.num_regs == 0));
        vm.run_loaded_module_stepped().expect("run");
        let ok = vm.get_global("__lazy_res");
        assert_eq!(vm.format_value(ok), "true,true,true,true,true,true,true,true");
    }

    #[test]
    fn bg_verified_module_failed_verify_stays_lazy_and_rejects_bad_fn() {
        // fn#0 (entry) is valid and returns 7; fn#1 (uncalled) escapes a raw UpvalCell.
        let mut mb = ModuleBuilder::new();
        let n0 = mb.intern_string("main");
        let n1 = mb.intern_string("bad");

        let mut e0 = Emitter::new();
        e0.emit_u8_i8(Opcode::LoadI8, 0, 7);
        e0.emit_u8(Opcode::Ret, 0);
        let f0 = mb.add_function(FuncBuild {
            name_str: n0,
            num_regs: 1,
            num_params: 0,
            num_ics: 0,
            num_upvalues: 0,
            flags: 0,
            code: e0.finish(),
            handlers: vec![],
        });

        let mut e1 = Emitter::new();
        e1.emit_u8(Opcode::LoadZero, 0);
        e1.emit_u8_u8(Opcode::NewCell, 1, 0);
        e1.emit_u8(Opcode::Ret, 1);
        let f1 = mb.add_function(FuncBuild {
            name_str: n1,
            num_regs: 2,
            num_params: 0,
            num_ics: 0,
            num_upvalues: 0,
            flags: 0,
            code: e1.finish(),
            handlers: vec![],
        });
        mb.set_entry(u32::from(f0));
        let bytes = mb.finish();

        let hv = crate::modules_rt::HeaderVerifiedModule::verify(bytes.into()).unwrap();
        let bg = crate::modules_rt::BgVerifiedModule::new(hv);
        let mut vm = Vm::new(VmConfig::default()).unwrap();
        let res = vm
            .run_bg_verified_script_bytes(bg.clone(), false, Value::UNDEFINED)
            .unwrap();
        assert_eq!(res.as_f64(), Some(7.0));
        assert!(!vm.modules[0].preverified);

        assert!(bg.verify().is_err());
        assert!(!bg.is_verified());
        assert!(!vm.modules[0].preverified);
        assert!(vm.ensure_verified_in(0, u32::from(f1)).is_err());
        assert!(!vm.modules[0].preverified);
    }

    #[test]
    fn bg_verified_module_late_verify_upgrades_preverified_and_clears_flag() {
        let mut mb = ModuleBuilder::new();
        let n0 = mb.intern_string("main");
        let n1 = mb.intern_string("helper");

        let mut e0 = Emitter::new();
        e0.emit_u8_i8(Opcode::LoadI8, 0, 11);
        e0.emit_u8(Opcode::Ret, 0);
        let f0 = mb.add_function(FuncBuild {
            name_str: n0,
            num_regs: 1,
            num_params: 0,
            num_ics: 0,
            num_upvalues: 0,
            flags: 0,
            code: e0.finish(),
            handlers: vec![],
        });

        let mut e1 = Emitter::new();
        e1.emit_u8_i8(Opcode::LoadI8, 0, 42);
        e1.emit_u8(Opcode::Ret, 0);
        let f1 = mb.add_function(FuncBuild {
            name_str: n1,
            num_regs: 1,
            num_params: 0,
            num_ics: 0,
            num_upvalues: 0,
            flags: 0,
            code: e1.finish(),
            handlers: vec![],
        });
        mb.set_entry(u32::from(f0));
        let bytes = mb.finish();

        let hv = crate::modules_rt::HeaderVerifiedModule::verify(bytes.into()).unwrap();
        let bg = crate::modules_rt::BgVerifiedModule::new(hv);
        let mut vm = Vm::new(VmConfig::default()).unwrap();
        let res = vm
            .run_bg_verified_script_bytes(bg.clone(), false, Value::UNDEFINED)
            .unwrap();
        assert_eq!(res.as_f64(), Some(11.0));
        assert!(!vm.modules[0].preverified);
        assert!(vm.modules[0].bg_verified.is_some());

        bg.verify().unwrap();
        assert!(bg.is_verified());
        vm.ensure_verified_in(0, u32::from(f1)).unwrap();
        assert!(vm.modules[0].preverified);
        assert!(vm.modules[0].bg_verified.is_none());
    }

    #[test]
    fn fast_descriptor_validation_preserves_get_before_set_error_order() {
        let src = r#"
            function check(desc) {
                try {
                    Object.defineProperty({}, 'x', desc);
                    return 'ok';
                } catch (e) {
                    return e.message;
                }
            }
            globalThis.__desc_order = check({ get: 1, set: 1 }) + '|' + check({ set: 1, get: 1 });
        "#;
        let ibc = ibex_compile::compile_source(
            src,
            &ibex_compile::CompileOptions {
                is_script: true,
                ..Default::default()
            },
        )
        .unwrap();
        let mut vm = Vm::new(VmConfig {
            lockdown: false,
            ..Default::default()
        })
        .unwrap();
        vm.run_module(ibc).unwrap();
        let val = vm.get_global("__desc_order");
        let got = vm.format_value(val);
        assert_eq!(got, "Getter must be a function|Getter must be a function");
    }
}
