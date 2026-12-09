use super::*;
use ibex_compile::{CompileOptions, compile_source};
use ibex_vm::VmConfig;

#[repr(C)]
struct TestPair {
    ok: u8,
    sum: i32,
}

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

unsafe extern "C" fn thunk_alias_write(
    args: *const IbxSeamCArg,
    ret_out: *mut IbxSeamCArg,
    _budget: *mut IbxBudget,
    _out_trap_msg: *mut *const c_char,
) -> u32 {
    unsafe {
        let a = (*args).buf;
        let b = (*args.add(1)).buf;
        let n = a.len.min(b.len) as usize;
        for i in 0..n {
            *b.ptr.add(i) = (*a.ptr.add(i)).wrapping_add(1);
        }
        (*ret_out).i32_v = n as i32;
        0
    }
}

unsafe extern "C" fn thunk_pod_pair(
    args: *const IbxSeamCArg,
    ret_out: *mut IbxSeamCArg,
    _budget: *mut IbxBudget,
    _out_trap_msg: *mut *const c_char,
) -> u32 {
    unsafe {
        let inp = &*((*args).pod_ptr as *const TestPair);
        let out = &mut *((*ret_out).pod_ptr as *mut TestPair);
        out.ok = inp.ok;
        out.sum = inp.sum + 10;
        0
    }
}

unsafe extern "C" fn thunk_trap_msg(
    _args: *const IbxSeamCArg,
    _ret_out: *mut IbxSeamCArg,
    _budget: *mut IbxBudget,
    out_trap_msg: *mut *const c_char,
) -> u32 {
    unsafe {
        *out_trap_msg = c"custom site trap".as_ptr();
        1
    }
}

#[test]
fn c_leaf_dispatch_buffers_pod_overlap_and_trap_parity() {
    let pod_fields = [
        IbxSeamCPodField {
            name: c"ok".as_ptr(),
            kind: IbxSeamCTypeKind::Bool as u8,
            byte_offset: core::mem::offset_of!(TestPair, ok) as u32,
        },
        IbxSeamCPodField {
            name: c"sum".as_ptr(),
            kind: IbxSeamCTypeKind::I32 as u8,
            byte_offset: core::mem::offset_of!(TestPair, sum) as u32,
        },
    ];
    let pod_desc = IbxSeamCPodDesc {
        byte_size: core::mem::size_of::<TestPair>() as u32,
        byte_align: core::mem::align_of::<TestPair>() as u32,
        num_fields: pod_fields.len() as u32,
        fields: pod_fields.as_ptr(),
    };
    let p_sum = [IbxSeamCParamDesc {
        kind: IbxSeamCTypeKind::TaU8 as u8,
        is_written: 0,
        pod_desc: core::ptr::null(),
    }];
    let p_alias = [
        IbxSeamCParamDesc {
            kind: IbxSeamCTypeKind::TaU8 as u8,
            is_written: 0,
            pod_desc: core::ptr::null(),
        },
        IbxSeamCParamDesc {
            kind: IbxSeamCTypeKind::TaU8 as u8,
            is_written: 1,
            pod_desc: core::ptr::null(),
        },
    ];
    let p_pod = [IbxSeamCParamDesc {
        kind: IbxSeamCTypeKind::PodStruct as u8,
        is_written: 0,
        pod_desc: &pod_desc,
    }];
    let fns = [
        IbxSeamCFnDesc {
            name: c"sumU8".as_ptr(),
            thunk: thunk_sum_u8,
            num_params: 1,
            params: p_sum.as_ptr(),
            ret_kind: IbxSeamCTypeKind::I32 as u8,
            ret_pod_desc: core::ptr::null(),
        },
        IbxSeamCFnDesc {
            name: c"copyInc".as_ptr(),
            thunk: thunk_alias_write,
            num_params: 2,
            params: p_alias.as_ptr(),
            ret_kind: IbxSeamCTypeKind::I32 as u8,
            ret_pod_desc: core::ptr::null(),
        },
        IbxSeamCFnDesc {
            name: c"bumpPair".as_ptr(),
            thunk: thunk_pod_pair,
            num_params: 1,
            params: p_pod.as_ptr(),
            ret_kind: IbxSeamCTypeKind::PodStruct as u8,
            ret_pod_desc: &pod_desc,
        },
        IbxSeamCFnDesc {
            name: c"boom".as_ptr(),
            thunk: thunk_trap_msg,
            num_params: 0,
            params: core::ptr::null(),
            ret_kind: IbxSeamCTypeKind::Void as u8,
            ret_pod_desc: core::ptr::null(),
        },
    ];
    let leaf = IbxSeamCLeafDesc {
        stem: c"unit_demo".as_ptr(),
        content_hash: 0x0123_4567_89ab_cdef,
        abi_version: IBX_SEAM_C_ABI_VERSION,
        is_t0: 1,
        num_fns: fns.len() as u32,
        fns: fns.as_ptr(),
    };

    let mut vm = Vm::new(VmConfig::default()).expect("vm");
    unsafe { install_c_leaves(&mut vm, &[&leaf as *const IbxSeamCLeafDesc]) }.expect("install");

    let script = r#"
        const D = Symbol("decline");
        const ns = globalThis["__ibx_leaf$unit_demo"];
        if (ns.hash !== "0123456789abcdef") throw new Error("bad hash");
        const a = new Uint8Array([10, 20, 30]);
        const b = new Uint8Array(3);
        const s = ns.fns.sumU8(D, a);
        if (s !== 60) throw new Error("sum=" + s);
        const n = ns.fns.copyInc(D, a, b);
        if (n !== 3 || b[0] !== 11 || b[2] !== 31) throw new Error("copyInc failed");
        // Overlap must throw RangeError, NEVER decline!
        let overlapMsg = "";
        try { ns.fns.copyInc(D, a, a.subarray(1)); } catch (e) { overlapMsg = e.name + ":" + e.message; }
        if (overlapMsg !== "RangeError:ibex-ts trap: aliased mutable buffer") throw new Error("overlap=" + overlapMsg);
        // POD struct roundtrip!
        const p = ns.fns.bumpPair(D, { ok: true, sum: 32 });
        if (!p || p.ok !== true || p.sum !== 42) throw new Error("pod=" + JSON.stringify(p));
        // Per-site verbatim trap message!
        let trapMsg = "";
        try { ns.fns.boom(D); } catch (e) { trapMsg = e.name + ":" + e.message; }
        if (trapMsg !== "RangeError:ibex-ts trap: custom site trap") throw new Error("trap=" + trapMsg);
        // Wrong type declines cleanly!
        const dec = ns.fns.sumU8(D, [1, 2, 3]);
        if (dec !== D) throw new Error("expected decline");
        globalThis.__c_leaf_ok = 42;
    "#;
    let ibc = compile_source(
        script,
        &CompileOptions {
            is_script: true,
            ..CompileOptions::default()
        },
    )
    .expect("compile");
    vm.run_module(ibc).expect("run");
    let a_ok = vm.roots.atoms.intern("__c_leaf_ok");
    let g = vm.roots.intrinsics.global_obj;
    let v = ibex_vm::object::get_prop_by_atom(&mut vm, Value::from_object(g), a_ok);
    assert_eq!(v.as_f64(), Some(42.0));
}
