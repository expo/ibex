//! Stage a fresh execution generation from verified bytecode and optional linked code.
//! @ref LLP 0037.000#what-ships-on-ios — exact unit binding before initialization.

use crate::abi::{AotEditRow, IBEX_AOT_ABI_VERSION, IbexAotFn};
use crate::{VerifiedModule, Vm, VmError};

/// Wire layout shared with the build-time Mach-O writer.
pub const UNIT_FORMAT: u32 = u32::from_le_bytes(*b"IBU2");

/// The only source of these records is a trusted, app-linked `ibex_unit_NAME`
/// symbol emitted by ibex3c for this runtime. Never cast downloaded bytes to this
/// type. The two relocations point to immutable arrays in the same signed image.
#[repr(C)]
pub struct LinkedAotUnit {
    format: u32,
    abi: u32,
    platform: u32,
    cpu_features: u32,
    byte_len: u64,
    num_functions: u64,
    bytecode: *const u8,
    functions: *const Option<IbexAotFn>,
    // Contiguous records after the last slot of the immutable function table.
    num_edit_rows: u64,
}

#[cfg(target_pointer_width = "64")]
const _: () = {
    assert!(size_of::<LinkedAotUnit>() == 56);
    assert!(core::mem::offset_of!(LinkedAotUnit, bytecode) == 32);
    assert!(core::mem::offset_of!(LinkedAotUnit, functions) == 40);
    assert!(core::mem::offset_of!(LinkedAotUnit, num_edit_rows) == 48);
};

// SAFETY: the arrays are immutable throughout the process and the functions
// take all mutable state from the calling VM.
unsafe impl Sync for LinkedAotUnit {}

fn platform() -> Option<u32> {
    if !cfg!(target_arch = "aarch64") {
        None
    } else if cfg!(target_os = "macos") {
        Some(1)
    } else if cfg!(target_os = "ios") {
        Some(if cfg!(target_abi = "sim") { 7 } else { 2 })
    } else {
        None
    }
}

impl LinkedAotUnit {
    fn bytes(&self) -> Result<&[u8], VmError> {
        if self.format != UNIT_FORMAT
            || self.abi != IBEX_AOT_ABI_VERSION
            || Some(self.platform) != platform()
            || self.cpu_features != 0
            || self.byte_len > isize::MAX as u64
            || self.bytecode.is_null()
            || self.functions.is_null()
            || self.num_edit_rows > self.num_functions
        {
            return Err(VmError::Verify("incompatible linked AOT unit".into()));
        }
        // SAFETY: the linked symbol owns byte_len bytes. Only the host can
        // obtain a reference to it through an unsafe extern static declaration.
        Ok(unsafe { std::slice::from_raw_parts(self.bytecode, self.byte_len as usize) })
    }

    /// Verify once and share the resulting module across fresh VMs.
    pub fn embedded(&self) -> Result<VerifiedModule, VmError> {
        VerifiedModule::from_bytes(self.bytes()?)
    }

    fn entries(&self, module: &VerifiedModule) -> Result<&[Option<IbexAotFn>], VmError> {
        // A different constant pool can change the meaning of an identical body.
        if self.bytes()? != module.bytes() {
            return Ok(&[]);
        }
        if self.num_functions != module.num_functions() as u64 {
            return Err(VmError::Verify("linked AOT function count mismatch".into()));
        }
        // SAFETY: this relocation points to the trusted linker table for the
        // exact bytecode above. Zero slots represent interpreter-only functions.
        Ok(unsafe { std::slice::from_raw_parts(self.functions, module.num_functions()) })
    }
}

/// One candidate module and its optional counterpart from the installed app.
pub struct AotUnit<'a> {
    pub module: &'a VerifiedModule,
    pub linked: Option<&'a LinkedAotUnit>,
}

#[derive(Debug, Eq, PartialEq)]
pub struct UnitBinding {
    pub module_id: u32,
    pub native_entries: usize,
    pub native_regions: usize,
}

impl Vm {
    // @ref LLP 0037.000#recover-speed-inside-the-same-call — bind after entry registration.
    /// # Safety
    /// The app linker must supply one allocation containing `num_functions`
    /// native slots followed by exactly `count` trusted records for that module.
    pub(crate) unsafe fn bind_linked_rows(
        &mut self,
        table: *const Option<IbexAotFn>,
        num_functions: usize,
        count: usize,
    ) -> Result<(), String> {
        if count == 0 {
            return Ok(());
        }
        if count > num_functions || table.is_null() {
            return Err("invalid linked region table".into());
        }
        // SAFETY: both arrays share a linker atom. The pointer table ends on
        // an eight-byte boundary, which also aligns the four-byte row fields.
        let rows = unsafe {
            std::slice::from_raw_parts(table.add(num_functions).cast::<AotEditRow>(), count)
        };
        self.bind_edit_rows(rows)
    }

    /// Consume a fresh, host-configured VM. Errors discard the whole candidate.
    /// No initializer runs until the host explicitly activates and runs a unit.
    /// Authentication, version policy, switching sessions and rollback belong to the host.
    pub fn stage_aot_units(
        mut self,
        units: &[AotUnit<'_>],
    ) -> Result<(Self, Vec<UnitBinding>), VmError> {
        if !self.modules.is_empty() || units.is_empty() {
            return Err(VmError::Verify(
                "staging requires a fresh VM and at least one unit".into(),
            ));
        }
        let mut bindings = Vec::with_capacity(units.len());
        for unit in units {
            let module_id = self.load_verified_module_id(unit.module)?;
            let mut native_entries = 0;
            let mut native_regions = 0;
            if let Some(linked) = unit.linked {
                let entries = linked.entries(unit.module)?;
                native_entries = entries.iter().flatten().count();
                if native_entries != 0 {
                    crate::jit_rt::ensure_jit_root_stack(&mut self);
                    self.bind_verified_entries(entries)
                        .map_err(VmError::Verify)?;
                }
                if !entries.is_empty() {
                    native_regions = linked.num_edit_rows as usize;
                    // SAFETY: entries() admitted the exact app-linked module.
                    unsafe { self.bind_linked_rows(linked.functions, entries.len(), native_regions) }
                        .map_err(VmError::Verify)?;
                }
            }
            bindings.push(UnitBinding {
                module_id,
                native_entries,
                native_regions,
            });
        }
        // A capability in one unit can leak through mutable globals to a
        // separately admitted package. Unattributed units count as distinct.
        if units.len() > 1
            && let Some((package, _)) = self.modules.iter().flat_map(|m| &m.declared_caps).next()
        {
            for m in &self.modules {
                let view = m.view();
                if m.declared_caps.iter().any(|(name, _)| name != package)
                    || (0..m.num_functions()).any(|i| {
                        let Some(f) = view.function_meta(i as u32) else {
                            return true;
                        };
                        f.package_str == u32::MAX
                            || view.string_to_rust(f.package_str).as_ref() != Some(package)
                    })
                {
                    self.require_frozen_global()?;
                    break;
                }
            }
        }
        Ok((self, bindings))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::abi::{CallFrame, DISPATCH_OK, VmState};
    use crate::modules_rt::FnCapabilityResolver;
    use crate::{RunOutcome, VmConfig};
    use ibex_bc::{Emitter, FuncBuild, ModuleBuilder, Opcode};
    use ibex_value::Value;

    fn package(name: &str, number: f64, grant: bool) -> VerifiedModule {
        let mut builder = ModuleBuilder::new();
        let name_str = builder.intern_string(name);
        let mut code = Emitter::new();
        code.emit_u8_u16(Opcode::LoadConstF64, 0, builder.add_const_f64(number));
        code.emit_u8(Opcode::Ret, 0);
        let id = builder.add_function(FuncBuild {
            name_str,
            num_regs: 1,
            num_params: 0,
            num_ics: 0,
            num_upvalues: 0,
            flags: 0,
            code: code.finish(),
            handlers: vec![],
        });
        builder.set_func_package_str(id, name_str);
        builder.set_entry(u32::from(id));
        if grant {
            builder.add_capability(name, "demo:read");
        }
        VerifiedModule::from_bytes(builder.finish()).unwrap()
    }

    unsafe extern "C" fn one(_: *mut VmState, _: *mut CallFrame, result: *mut u64) -> i32 {
        unsafe { *result = Value::from_f64(1.).raw() };
        DISPATCH_OK
    }

    #[test]
    fn exact_bytes_and_abi_before_native_registration() {
        let base = package("lib", 1., false);
        let edit = package("lib", 2., false);
        let code = |m: &VerifiedModule| {
            let v = ibex_bc::verify_module_header(m.bytes()).unwrap();
            v.function_code(&v.function_meta(0).unwrap())
                .unwrap()
                .to_vec()
        };
        assert_eq!(code(&base), code(&edit));
        assert_ne!(base.bytes(), edit.bytes());
        let functions: [Option<IbexAotFn>; 1] = [Some(one)];
        let mut linked = LinkedAotUnit {
            format: UNIT_FORMAT,
            abi: IBEX_AOT_ABI_VERSION,
            platform: 0,
            cpu_features: 0,
            byte_len: base.bytes().len() as u64,
            num_functions: 1,
            bytecode: base.bytes().as_ptr(),
            functions: functions.as_ptr(),
            num_edit_rows: 0,
        };
        assert!(linked.embedded().is_err());
        let Some(host) = platform() else { return };
        linked.platform = host;
        linked.abi -= 1;
        assert!(linked.entries(&base).is_err());
        linked.abi += 1;
        linked.num_functions = 2;
        assert!(linked.entries(&base).is_err());
        linked.num_functions = 1;
        linked.cpu_features = 1;
        assert!(linked.entries(&base).is_err());
        linked.cpu_features = 0;
        linked.num_edit_rows = 2;
        assert!(linked.embedded().is_err());
        linked.num_edit_rows = 0;
        assert_eq!(linked.embedded().unwrap().bytes(), base.bytes());
        let units = [
            AotUnit {
                module: &base,
                linked: Some(&linked),
            },
            AotUnit {
                module: &edit,
                linked: Some(&linked),
            },
        ];
        let (mut vm, bindings) = Vm::new(VmConfig::default())
            .unwrap()
            .stage_aot_units(&units)
            .unwrap();
        assert_eq!(bindings[0].native_entries, 1);
        assert_eq!(bindings[1].native_entries, 0);
        for (binding, expected) in bindings.iter().zip([1., 2.]) {
            vm.activate_module(binding.module_id);
            let RunOutcome::Completed(value) = vm.run_loaded_module_stepped().unwrap() else {
                panic!()
            };
            assert_eq!(value.as_f64(), Some(expected));
        }
        assert!(vm.stage_aot_units(&units).is_err());
    }

    #[test]
    fn grants_and_lockdown_apply_across_unit_boundaries() {
        let lib = package("lib", 1., true);
        let app = package("app", 2., false);
        let units = [
            AotUnit {
                module: &lib,
                linked: None,
            },
            AotUnit {
                module: &app,
                linked: None,
            },
        ];
        let fresh = || {
            Vm::new(VmConfig {
                lockdown: false,
                ..Default::default()
            })
            .unwrap()
        };
        assert!(
            matches!(fresh().stage_aot_units(&units), Err(VmError::Verify(s)) if s.contains("no capability resolver"))
        );
        let configured = || {
            let mut vm = fresh();
            vm.set_cap_resolver(Box::new(FnCapabilityResolver::new(
                |p, c| p == "lib" && c == "demo:read",
                |_, _, _| Ok(Value::UNDEFINED),
            )));
            vm
        };
        assert!(
            matches!(configured().stage_aot_units(&units), Err(VmError::Verify(s)) if s.contains("frozen globalThis"))
        );
        let mut vm = configured();
        vm.lockdown_intrinsics_with_options(true);
        let (vm, bindings) = vm.stage_aot_units(&units).unwrap();
        assert!(bindings.iter().all(|b| b.native_entries == 0));
        assert!(vm.roots.jit_root_stack.is_empty());
    }
}
