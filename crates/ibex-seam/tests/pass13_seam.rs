//! Pass 13 `ibex-seam` C-leaf dispatcher security & lifecycle regression tests (C1–C5).

use core::ffi::c_char;
use ibex_compile::{CompileOptions, compile_source};
use ibex_seam::c_leaf::{
    IBX_SEAM_C_ABI_VERSION, IbxBudget, IbxSeamCArg, IbxSeamCFnDesc, IbxSeamCLeafDesc,
    IbxSeamCParamDesc, IbxSeamCTypeKind, c_leaf_dispatcher, install_c_leaves,
    install_c_leaves_named,
};
use ibex_vm::{InterruptHandle, Vm, VmConfig, VmError, save_snapshot};

unsafe extern "C" fn thunk_sum_u8(
    args: *const IbxSeamCArg,
    ret_out: *mut IbxSeamCArg,
    _budget: *mut IbxBudget,
    _out_trap_msg: *mut *const c_char,
) -> u32 {
    unsafe {
        let buf = (*args).buf;
        let mut acc: i32 = 0;
        for i in 0..(buf.len as usize) {
            acc = acc.wrapping_add(*buf.ptr.add(i) as i32);
        }
        (*ret_out).i32_v = acc;
        0
    }
}

unsafe extern "C" fn thunk_write_marker(
    args: *const IbxSeamCArg,
    ret_out: *mut IbxSeamCArg,
    _budget: *mut IbxBudget,
    _out_trap_msg: *mut *const c_char,
) -> u32 {
    unsafe {
        let buf = (*args).buf;
        if buf.len > 0 {
            *buf.ptr = 0xAB;
        }
        (*ret_out).i32_v = buf.len as i32;
        0
    }
}

/// Pinned heap-allocated leaf descriptor bundle that stays valid for the lifetime of a test.
struct TestLeaves {
    _p_ro: Box<[IbxSeamCParamDesc; 1]>,
    _p_rw: Box<[IbxSeamCParamDesc; 1]>,
    _fns: Box<[IbxSeamCFnDesc; 2]>,
    leaf1: Box<IbxSeamCLeafDesc>,
    leaf2: Box<IbxSeamCLeafDesc>,
    leaf3: Box<IbxSeamCLeafDesc>,
}

impl TestLeaves {
    fn new() -> Self {
        let p_ro = Box::new([IbxSeamCParamDesc {
            kind: IbxSeamCTypeKind::TaU8 as u8,
            is_written: 0,
            pod_desc: core::ptr::null(),
        }]);
        let p_rw = Box::new([IbxSeamCParamDesc {
            kind: IbxSeamCTypeKind::TaU8 as u8,
            is_written: 1,
            pod_desc: core::ptr::null(),
        }]);
        let fns = Box::new([
            IbxSeamCFnDesc {
                name: c"sumU8".as_ptr(),
                thunk: thunk_sum_u8,
                num_params: 1,
                params: p_ro.as_ptr(),
                ret_kind: IbxSeamCTypeKind::I32 as u8,
                ret_pod_desc: core::ptr::null(),
            },
            IbxSeamCFnDesc {
                name: c"markU8".as_ptr(),
                thunk: thunk_write_marker,
                num_params: 1,
                params: p_rw.as_ptr(),
                ret_kind: IbxSeamCTypeKind::I32 as u8,
                ret_pod_desc: core::ptr::null(),
            },
        ]);
        let fns_ptr = fns.as_ptr();
        let num_fns = fns.len() as u32;
        let leaf1 = Box::new(IbxSeamCLeafDesc {
            stem: c"p13_leaf1".as_ptr(),
            content_hash: 0x1111_2222_3333_4444,
            abi_version: IBX_SEAM_C_ABI_VERSION,
            is_t0: 1,
            num_fns,
            fns: fns_ptr,
        });
        let leaf2 = Box::new(IbxSeamCLeafDesc {
            stem: c"p13_leaf2".as_ptr(),
            content_hash: 0x5555_6666_7777_8888,
            abi_version: IBX_SEAM_C_ABI_VERSION,
            is_t0: 1,
            num_fns,
            fns: fns_ptr,
        });
        let leaf3 = Box::new(IbxSeamCLeafDesc {
            stem: c"p13_leaf3".as_ptr(),
            content_hash: 0x9999_aaaa_bbbb_cccc,
            abi_version: IBX_SEAM_C_ABI_VERSION,
            is_t0: 1,
            num_fns,
            fns: fns_ptr,
        });
        Self {
            _p_ro: p_ro,
            _p_rw: p_rw,
            _fns: fns,
            leaf1,
            leaf2,
            leaf3,
        }
    }

    fn ptr1(&self) -> *const IbxSeamCLeafDesc {
        &*self.leaf1 as *const IbxSeamCLeafDesc
    }
    fn ptr2(&self) -> *const IbxSeamCLeafDesc {
        &*self.leaf2 as *const IbxSeamCLeafDesc
    }
    fn ptr3(&self) -> *const IbxSeamCLeafDesc {
        &*self.leaf3 as *const IbxSeamCLeafDesc
    }
}

fn run_script(vm: &mut Vm, src: &str) -> Result<(), VmError> {
    let ibc = compile_source(
        src,
        &CompileOptions {
            is_script: true,
            ..Default::default()
        },
    )
    .expect("compile");
    vm.run_module(ibc).map(|_| ())
}

#[test]
fn c1_multi_leaf_install_under_gc_stress_survives_compaction() {
    let tl = TestLeaves::new();
    let mut vm = Vm::new(VmConfig::default()).expect("vm");
    vm.heap.gc_stress = true;
    vm.state.gc_stress = 1;
    unsafe { install_c_leaves(&mut vm, &[tl.ptr1(), tl.ptr2(), tl.ptr3()]) }
        .expect("install under gc_stress");
    run_script(
        &mut vm,
        r#"
        const D = Symbol("d");
        const u = new Uint8Array([3, 4, 5]);
        const s1 = globalThis["__ibx_leaf$p13_leaf1"].fns.sumU8(D, u);
        const s2 = globalThis["__ibx_leaf$p13_leaf2"].fns.sumU8(D, u);
        const s3 = globalThis["__ibx_leaf$p13_leaf3"].fns.sumU8(D, u);
        if (s1 !== 12 || s2 !== 12 || s3 !== 12) throw new Error("bad sums: " + [s1, s2, s3]);
        "#,
    )
    .expect("run under gc_stress");
}

#[test]
fn c2_reparented_u8_proto_to_object_proto_declines_after_lockdown() {
    let tl = TestLeaves::new();
    let mut vm = Vm::new(VmConfig {
        lockdown: false,
        ..VmConfig::default()
    })
    .expect("vm");
    unsafe { install_c_leaves(&mut vm, &[tl.ptr1()]) }.expect("install");
    // Reparent Uint8Array.prototype directly to Object.prototype (skipping %TypedArray%.prototype)
    // BEFORE locking down intrinsics!
    run_script(
        &mut vm,
        "Object.setPrototypeOf(Uint8Array.prototype, Object.prototype);",
    )
    .expect("reparent");
    vm.lockdown_intrinsics();
    run_script(
        &mut vm,
        r#"
        const D = Symbol("d");
        const r = globalThis["__ibx_leaf$p13_leaf1"].fns.sumU8(D, new Uint8Array([1, 2, 3]));
        if (r !== D) throw new Error("expected decline on reparented Uint8Array.prototype, got " + String(r));
        "#,
    )
    .expect("must decline");
}

#[test]
fn c3_spoofed_arraybuffer_getter_on_typed_array_proto_declines_after_lockdown() {
    let tl = TestLeaves::new();
    let mut vm = Vm::new(VmConfig {
        lockdown: false,
        ..VmConfig::default()
    })
    .expect("vm");
    unsafe { install_c_leaves(&mut vm, &[tl.ptr1()]) }.expect("install");
    // Swap %TypedArray%.prototype.byteLength getter with ArrayBuffer.prototype.byteLength getter
    // (same `.name === "get byteLength"`, different BuiltinId!).
    run_script(
        &mut vm,
        r#"
        const taProto = Object.getPrototypeOf(Uint8Array.prototype);
        const abGetter = Object.getOwnPropertyDescriptor(ArrayBuffer.prototype, "byteLength").get;
        Object.defineProperty(taProto, "byteLength", { get: abGetter, configurable: true });
        "#,
    )
    .expect("spoof getter");
    vm.lockdown_intrinsics();
    run_script(
        &mut vm,
        r#"
        const D = Symbol("d");
        const r = globalThis["__ibx_leaf$p13_leaf1"].fns.sumU8(D, new Uint8Array([1, 2, 3]));
        if (r !== D) throw new Error("expected decline on spoofed byteLength getter, got " + String(r));
        "#,
    )
    .expect("must decline");
}

#[test]
fn c4_realm_template_reset_and_ibs0_snapshot_restore_rehydrate_c_leaves() {
    let tl = TestLeaves::new();
    let leaves = [tl.ptr1(), tl.ptr2()];
    let mut vm = Vm::new(VmConfig::default()).expect("vm");
    unsafe { install_c_leaves_named(&mut vm, "pass13_c_leaves", &leaves) }.expect("install");

    // 1. RealmTemplate capture + reset_from_template (clears host_seam_registry) + re-install (reversed order!)
    let tmpl = vm.capture_realm_template().expect("capture template");
    vm.reset_from_template(&tmpl).expect("reset_from_template");
    let reversed = [tl.ptr2(), tl.ptr1()];
    unsafe { install_c_leaves_named(&mut vm, "pass13_c_leaves", &reversed) }
        .expect("rehydrate after template reset");
    run_script(
        &mut vm,
        r#"
        const D = Symbol("d");
        const u = new Uint8Array([7, 8]);
        if (globalThis["__ibx_leaf$p13_leaf1"].fns.sumU8(D, u) !== 15) throw new Error("leaf1 failed");
        if (globalThis["__ibx_leaf$p13_leaf2"].fns.sumU8(D, u) !== 15) throw new Error("leaf2 failed");
        "#,
    )
    .expect("post-reset invoke");

    // 2. IBS0 snapshot save + restore + re-install
    let snap = save_snapshot(&mut vm).expect("save_snapshot");
    let mut restored = Vm::from_snapshot_with_natives(
        &snap,
        ibex_heap::DEFAULT_MAX_HEAP_BYTES,
        vec![("pass13_c_leaves", c_leaf_dispatcher())],
    )
    .expect("restore snapshot");
    unsafe { install_c_leaves_named(&mut restored, "pass13_c_leaves", &leaves) }
        .expect("rehydrate after IBS0 restore");
    run_script(
        &mut restored,
        r#"
        const D = Symbol("d");
        const u = new Uint8Array([10, 20, 30]);
        if (globalThis["__ibx_leaf$p13_leaf1"].fns.sumU8(D, u) !== 60) throw new Error("snap leaf1 failed");
        if (globalThis["__ibx_leaf$p13_leaf2"].fns.sumU8(D, u) !== 60) throw new Error("snap leaf2 failed");
        "#,
    )
    .expect("post-snapshot invoke");
}

#[test]
fn c5_arity_symbol_validation_and_pre_envelope_interrupt_abort() {
    let tl = TestLeaves::new();
    let ih = InterruptHandle::new();
    let mut vm = Vm::new(VmConfig::default()).expect("vm");
    vm.set_interrupt_handle(Some(ih.clone()));
    unsafe { install_c_leaves(&mut vm, &[tl.ptr1()]) }.expect("install");

    // Non-symbol args[0], missing args, and extra args must throw TypeError.
    run_script(
        &mut vm,
        r#"
        globalThis.D = Symbol("d");
        const fnSum = globalThis["__ibx_leaf$p13_leaf1"].fns.sumU8;
        const u = new Uint8Array([1, 2]);
        for (const call of [
            () => fnSum(123, u),
            () => fnSum(globalThis.D),
            () => fnSum(globalThis.D, u, 999),
        ]) {
            let threw = false;
            try { call(); } catch (e) { threw = e instanceof TypeError; }
            if (!threw) throw new Error("expected TypeError on invalid invocation");
        }
        globalThis.b = new Uint8Array([0]);
        "#,
    )
    .expect("arity/symbol checks");

    // Pre-signaled InterruptHandle::request_abort must abort BEFORE thunk_write_marker mutates `b[0]`.
    let fn_v = {
        let g = vm.get_global("__ibx_leaf$p13_leaf1");
        let a_fns = vm.roots.atoms.intern("fns");
        let fns_v = ibex_vm::object::get_prop_by_atom(&mut vm, g, a_fns);
        let a_mark = vm.roots.atoms.intern("markU8");
        ibex_vm::object::get_prop_by_atom(&mut vm, fns_v, a_mark)
    };
    let d_val = vm.get_global("D");
    let b_val = vm.get_global("b");
    ih.request_abort();
    let call_res = vm.call_value(fn_v, ibex_value::Value::UNDEFINED, &[d_val, b_val]);
    assert!(call_res.is_err(), "direct call_value under abort interrupt must fail");
    ih.clear();
    let b_ptr = vm.get_global("b").as_ptr().unwrap();
    assert_eq!(
        ibex_vm::object::typed_array_get(&vm, b_ptr, 0).as_f64(),
        Some(0.0),
        "buffer must not be mutated when InterruptHandle is already signaled"
    );
}
