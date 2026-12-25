use crate::error::{
    IBEX_JSI_BOOL, IBEX_JSI_GLOBAL, IBEX_JSI_NULL, IBEX_JSI_NUMBER, IBEX_JSI_OBJECT, IBEX_JSI_OK,
    IBEX_JSI_RAW_VALUE, IBEX_JSI_SYMBOL, IBEX_JSI_UNDEFINED, IbexJsiError, IbexJsiValue,
    set_js_error, set_native_error, take_callback_error,
};
use crate::handles::{
    CB_MAX_DEPTH, CB_SLOTS_PER_FRAME, CppOwnerGuard, HostFnBucket, IbexJsiHandle, IbexJsiRuntime,
};
use crate::values::{atom_to_utf8_string, propname_to_utf8};
pub use crate::host_object::*;
use ibex_heap::{CellHeader, CellKind, NativeFnCell, ObjectCell};
use ibex_value::{HeapPtr32, SmallValue, Value};
use ibex_vm::builtins::BuiltinId;
use ibex_vm::host::{
    alloc_external_native_fn_with_length, register_external_native,
};
use ibex_vm::object::{
    alloc_object_with_proto, get_prop_by_atom, put_own_prop_unchecked,
    put_own_prop_with_attrs,
};
use ibex_vm::shape::PROP_CONFIGURABLE;
use ibex_vm::{Vm, construct_value};
use std::ffi::c_void;
use std::ptr;

pub type IbexJsiDestroyFn = unsafe extern "C" fn(user_data: *mut c_void);

pub type IbexJsiHostFnCall = unsafe extern "C" fn(
    user_data: *mut c_void,
    this_val: IbexJsiValue,
    args: *const IbexJsiValue,
    arg_count: usize,
    out_result: *mut IbexJsiValue,
    out_err: *mut IbexJsiError,
);

pub type IbexJsiHostObjGetFn = unsafe extern "C" fn(
    user_data: *mut c_void,
    prop_name: IbexJsiHandle,
    prop_atom: u32,
    out_result: *mut IbexJsiValue,
    out_err: *mut IbexJsiError,
);

pub type IbexJsiHostObjSetFn = unsafe extern "C" fn(
    user_data: *mut c_void,
    prop_name: IbexJsiHandle,
    prop_atom: u32,
    value: IbexJsiValue,
    out_err: *mut IbexJsiError,
);

pub type IbexJsiHandlePushFn = unsafe extern "C" fn(list_ctx: *mut c_void, handle: IbexJsiHandle);

pub type IbexJsiHostObjKeysFn = unsafe extern "C" fn(
    user_data: *mut c_void,
    list_ctx: *mut c_void,
    push_handle: IbexJsiHandlePushFn,
    out_err: *mut IbexJsiError,
);

pub struct HostFnSlot {
    pub call_fn: IbexJsiHostFnCall,
    pub guard: CppOwnerGuard,
    pub weak: ibex_vm::HostRoot,
    pub external_bytes: usize,
}

/// Stored in `IbexJsiRuntime::host_obj_slots` and indexed directly by SMI slot 0 of the
/// HostObject's `ProxyCell::target`.
pub struct HostObjectSlot {
    pub get_fn: IbexJsiHostObjGetFn,
    pub set_fn: IbexJsiHostObjSetFn,
    pub keys_fn: IbexJsiHostObjKeysFn,
    pub guard: CppOwnerGuard,
    pub weak: ibex_vm::HostRoot,
    pub external_bytes: usize,
}

const MAX_OPS_PER_BUCKET: usize = 0x7FFF;

fn dispatch_host_function(
    vm: &mut Vm,
    this_val: Value,
    args: &[Value],
    op_id: u16,
) -> Result<Value, Value> {
    let Some(rt) = IbexJsiRuntime::from_vm_fast(vm) else {
        return Err(vm.make_type_error("IbexJsiRuntime is no longer active"));
    };
    dispatch_host_function_bucket(rt, vm, 0, op_id, this_val, args)
}

macro_rules! bucket_trampoline {
    ($name:ident, $idx:expr) => {
        fn $name(vm: &mut Vm, this_val: Value, args: &[Value], op_id: u16) -> Result<Value, Value> {
            let Some(rt) = IbexJsiRuntime::from_vm_fast(vm) else {
                return Err(vm.make_type_error("IbexJsiRuntime is no longer active"));
            };
            dispatch_host_function_bucket(rt, vm, $idx, op_id, this_val, args)
        }
    };
}

bucket_trampoline!(dispatch_bucket_1, 1);
bucket_trampoline!(dispatch_bucket_2, 2);
bucket_trampoline!(dispatch_bucket_3, 3);
bucket_trampoline!(dispatch_bucket_4, 4);
bucket_trampoline!(dispatch_bucket_5, 5);
bucket_trampoline!(dispatch_bucket_6, 6);
bucket_trampoline!(dispatch_bucket_7, 7);

const BUCKET_TRAMPOLINES: [ibex_vm::builtins::ExternalNativeFn; 8] = [
    dispatch_host_function,
    dispatch_bucket_1,
    dispatch_bucket_2,
    dispatch_bucket_3,
    dispatch_bucket_4,
    dispatch_bucket_5,
    dispatch_bucket_6,
    dispatch_bucket_7,
];

pub(crate) fn release_c_value_if_handle(rt: &IbexJsiRuntime, val: IbexJsiValue) {
    if val.kind >= IBEX_JSI_SYMBOL && val.kind <= IBEX_JSI_OBJECT {
        let h = unsafe { val.data.handle };
        if h != 0 {
            rt.release_handle_immediate(h);
        }
    }
}

#[inline(always)]
pub(crate) fn box_immediate_value(val: Value) -> Option<IbexJsiValue> {
    if let Some(n) = val.as_f64() {
        Some(IbexJsiValue::from_number(n))
    } else if val.is_undefined() {
        Some(IbexJsiValue::UNDEFINED)
    } else if let Some(b) = val.as_bool() {
        Some(IbexJsiValue::from_bool(b))
    } else if val.is_null() {
        Some(IbexJsiValue::NULL)
    } else {
        None
    }
}

#[inline(never)]
#[allow(clippy::too_many_arguments)]
fn invoke_host_fn_with_borrowed_args(
    rt: &IbexJsiRuntime,
    call_fn: IbexJsiHostFnCall,
    user_data: *mut c_void,
    is_global_this: bool,
    this_val: Value,
    args: &[Value],
    out_val: &mut IbexJsiValue,
    out_err_ptr: *mut IbexJsiError,
) {
    let depth = rt.cb_depth.get();
    if args.len() <= 8 && depth < CB_MAX_DEPTH {
        rt.cb_depth.set(depth + 1);
        let base = depth * CB_SLOTS_PER_FRAME;
        let use_slab = !rt.cb_slab_base.get().is_null();
        let mut written_mask: u16 = 0;

        let c_this = if is_global_this {
            IbexJsiValue::from_handle(IBEX_JSI_GLOBAL, 0)
        } else {
            let mut wrote = false;
            let cv = if use_slab {
                rt.box_borrowed_slab_value(this_val, base, &mut wrote)
            } else {
                let cb_handles = unsafe { &*rt.cb_root_handles.get() };
                rt.box_borrowed_value(this_val, cb_handles[base], &mut wrote)
            };
            if wrote {
                written_mask |= 1;
            }
            cv
        };

        let mut stack_args: [std::mem::MaybeUninit<IbexJsiValue>; 8] =
            [const { std::mem::MaybeUninit::uninit() }; 8];
        if use_slab {
            for (i, &a) in args.iter().enumerate() {
                let mut wrote = false;
                stack_args[i].write(rt.box_borrowed_slab_value(a, base + 1 + i, &mut wrote));
                if wrote {
                    written_mask |= 1u16 << (i + 1);
                }
            }
        } else {
            let cb_handles = unsafe { &*rt.cb_root_handles.get() };
            for (i, &a) in args.iter().enumerate() {
                let mut wrote = false;
                stack_args[i].write(rt.box_borrowed_value(a, cb_handles[base + 1 + i], &mut wrote));
                if wrote {
                    written_mask |= 1u16 << (i + 1);
                }
            }
        }

        unsafe {
            call_fn(
                user_data,
                c_this,
                if args.is_empty() {
                    ptr::null()
                } else {
                    stack_args.as_ptr().cast::<IbexJsiValue>()
                },
                args.len(),
                out_val,
                out_err_ptr,
            );
        }

        if written_mask != 0 {
            let mut mask = written_mask;
            if use_slab {
                while mask != 0 {
                    let bit = mask.trailing_zeros() as usize;
                    rt.write_cb_slab_slot(base + bit, Value::UNDEFINED);
                    mask &= mask - 1;
                }
            } else {
                let cb_handles = unsafe { &*rt.cb_root_handles.get() };
                while mask != 0 {
                    let bit = mask.trailing_zeros() as usize;
                    rt.write_borrowed_slot(cb_handles[base + bit], Value::UNDEFINED);
                    mask &= mask - 1;
                }
            }
        }
        rt.cb_depth.set(depth);
    } else {
        let c_this = rt.box_this_value(this_val);
        if args.len() <= 8 {
            let mut stack_args = [IbexJsiValue::UNDEFINED; 8];
            for (dst, &a) in stack_args.iter_mut().zip(args.iter()) {
                *dst = rt.box_value(a);
            }
            unsafe {
                call_fn(
                    user_data,
                    c_this,
                    if args.is_empty() {
                        ptr::null()
                    } else {
                        stack_args.as_ptr()
                    },
                    args.len(),
                    out_val,
                    out_err_ptr,
                );
            }
        } else {
            let mut heap_args = Vec::with_capacity(args.len());
            for &a in args {
                heap_args.push(rt.box_value(a));
            }
            unsafe {
                call_fn(
                    user_data,
                    c_this,
                    heap_args.as_ptr(),
                    heap_args.len(),
                    out_val,
                    out_err_ptr,
                );
            }
        }
    }
}

fn dispatch_host_function_bucket(
    rt: &IbexJsiRuntime,
    vm: &mut Vm,
    bucket_idx: usize,
    op_id: u16,
    this_val: Value,
    args: &[Value],
) -> Result<Value, Value> {
    // Consume new.target if invoked via `new` so construct_targets stays balanced.
    if vm.has_construct_targets() {
        let _ = vm.take_external_new_target();
    }
    if rt.check_native_stack(vm) {
        return Err(vm.make_range_error("Maximum call stack size exceeded"));
    }
    let (call_fn, user_data) = {
        let buckets = unsafe { &*rt.host_fn_buckets.get() };
        let Some(slot) = buckets
            .get(bucket_idx)
            .and_then(|b| b.slots.get(op_id as usize))
            .and_then(|s| s.as_ref())
        else {
            return Err(vm.make_type_error("HostFunction slot is no longer valid"));
        };
        (slot.call_fn, slot.guard.ptr)
    };

    let is_global_this = this_val == Value::from_object(vm.roots.intrinsics.global_obj);
    rt.with_active_vm(vm, || {
        let mut out_val = IbexJsiValue::UNDEFINED;
        let mut out_err_uninit = std::mem::MaybeUninit::<IbexJsiError>::uninit();
        let out_err_ptr = out_err_uninit.as_mut_ptr();
        unsafe { (*out_err_ptr).status = IBEX_JSI_OK };

        if is_global_this && args.is_empty() {
            unsafe {
                call_fn(
                    user_data,
                    IbexJsiValue::from_handle(IBEX_JSI_GLOBAL, 0),
                    ptr::null(),
                    0,
                    &mut out_val,
                    out_err_ptr,
                );
            }
        } else if is_global_this
            && args.len() == 1
            && let Some(a0) = box_immediate_value(args[0])
        {
            unsafe {
                call_fn(
                    user_data,
                    IbexJsiValue::from_handle(IBEX_JSI_GLOBAL, 0),
                    &a0,
                    1,
                    &mut out_val,
                    out_err_ptr,
                );
            }
        } else if is_global_this
            && args.len() == 2
            && let (Some(a0), Some(a1)) =
                (box_immediate_value(args[0]), box_immediate_value(args[1]))
        {
            let a = [a0, a1];
            unsafe {
                call_fn(
                    user_data,
                    IbexJsiValue::from_handle(IBEX_JSI_GLOBAL, 0),
                    a.as_ptr(),
                    2,
                    &mut out_val,
                    out_err_ptr,
                );
            }
        } else {
            invoke_host_fn_with_borrowed_args(
                rt,
                call_fn,
                user_data,
                is_global_this,
                this_val,
                args,
                &mut out_val,
                out_err_ptr,
            );
        }

        if unsafe { (*out_err_ptr).status } != IBEX_JSI_OK {
            release_c_value_if_handle(rt, out_val);
            let out_err = unsafe { &mut *out_err_ptr };
            return Err(take_callback_error(rt, out_err, "HostFunction"));
        }

        match out_val.kind {
            IBEX_JSI_UNDEFINED => Ok(Value::UNDEFINED),
            IBEX_JSI_NUMBER => Ok(Value::from_f64(unsafe { out_val.data.number })),
            IBEX_JSI_BOOL => Ok(Value::from_bool(unsafe { out_val.data.boolean })),
            IBEX_JSI_NULL => Ok(Value::NULL),
            IBEX_JSI_RAW_VALUE => Ok(Value(unsafe { out_val.data.handle })),
            _ => {
                let res = rt.unbox_value(out_val);
                release_c_value_if_handle(rt, out_val);
                Ok(res)
            }
        }
    })
}

pub(crate) fn find_host_fn_slot(rt: &IbexJsiRuntime, val: Value) -> Option<(usize, u16)> {
    let ptr = val.as_ptr().filter(|_| val.is_object())?;
    let raw = rt.vm_ref().heap.ptr_to_raw(ptr);
    let hdr = unsafe { *raw.cast::<CellHeader>() };
    if hdr.kind() != Some(CellKind::NativeFn) || hdr.extra != BuiltinId::InvokeExternalNative as u32
    {
        return None;
    }
    let packed = unsafe { (*raw.cast::<NativeFnCell>()).bound_cap };
    let mod_id = (packed >> 16) as u16;
    let op_id = (packed & 0x7FFF) as u16;
    let buckets = unsafe { &*rt.host_fn_buckets.get() };
    for (idx, b) in buckets.iter().enumerate() {
        if b.mod_id == mod_id {
            if b.slots
                .get(op_id as usize)
                .and_then(|s| s.as_ref())
                .is_some()
            {
                return Some((idx, op_id));
            }
            return None;
        }
    }
    None
}

fn alloc_host_fn_bucket_slot(rt: &IbexJsiRuntime) -> Option<(usize, u16, u16)> {
    let buckets = unsafe { &mut *rt.host_fn_buckets.get() };
    for (idx, b) in buckets.iter_mut().enumerate() {
        if let Some(op) = b.free_ops.pop() {
            return Some((idx, b.mod_id, op));
        }
        if b.slots.len() < MAX_OPS_PER_BUCKET {
            let op = b.slots.len() as u16;
            b.slots.push(None);
            return Some((idx, b.mod_id, op));
        }
    }
    let idx = buckets.len();
    if idx >= BUCKET_TRAMPOLINES.len() {
        return None;
    }
    let mod_id = register_external_native(rt.vm_mut(), BUCKET_TRAMPOLINES[idx]);
    buckets.push(HostFnBucket {
        mod_id,
        slots: vec![None],
        free_ops: Vec::new(),
    });
    Some((idx, mod_id, 0u16))
}

/// @ref LLP 0038#2-c-abi-ownership-rules -- caller retains `user_data` ownership on any error
#[allow(clippy::too_many_arguments)]
fn create_host_function_named(
    rt: &IbexJsiRuntime,
    name_str: &str,
    param_count: u32,
    user_data: *mut c_void,
    call_fn: IbexJsiHostFnCall,
    destroy_fn: Option<IbexJsiDestroyFn>,
    out: *mut IbexJsiHandle,
    err: *mut IbexJsiError,
) -> u32 {
    rt.drain_released_handles();
    // Allocate or reuse an (mod_id, op_id) slot across buckets, reclaiming dead functions if full.
    let (bucket_idx, mod_id, op_id) = match alloc_host_fn_bucket_slot(rt) {
        Some(slot) => slot,
        None => {
            if rt.try_reclaim_before_oom()
                && let Some(slot) = alloc_host_fn_bucket_slot(rt)
            {
                slot
            } else {
                return unsafe { set_native_error(err, "Too many live HostFunctions") };
            }
        }
    };

    let inline_len = param_count.min(u16::MAX as u32) as u16;
    let fn_ptr =
        match alloc_external_native_fn_with_length(rt.vm_mut(), name_str, mod_id, op_id, inline_len)
        {
            Ok(p) => p,
            Err(_) => {
                if rt.try_reclaim_before_oom()
                    && let Ok(p) = alloc_external_native_fn_with_length(
                        rt.vm_mut(),
                        name_str,
                        mod_id,
                        op_id,
                        inline_len,
                    )
                {
                    p
                } else {
                    unsafe { (&mut *rt.host_fn_buckets.get())[bucket_idx].free_ops.push(op_id) };
                    return unsafe { set_native_error(err, "Out of memory allocating HostFunction") };
                }
            }
        };
    let fn_handle = rt.pin_value(Value::from_object(fn_ptr));

    // Only materialize an aux `.length` slot when `param_count` exceeds inline `u16` range.
    if param_count > u16::MAX as u32 {
        let setup_res: Result<(), ()> = (|| {
            let vm = rt.vm_mut();
            let fn_val = rt.read_handle(fn_handle).ok_or(())?;
            let mut scope = vm.root_scope();
            let h_fn = scope.root(fn_val);
            let len_atom = scope.vm().roots.atoms.intern("length");
            let p = scope.get_ptr(h_fn);
            put_own_prop_with_attrs(
                scope.vm(),
                p,
                len_atom,
                Value::from_f64(param_count as f64),
                PROP_CONFIGURABLE,
            )
            .map_err(|_| ())
        })();
        if setup_res.is_err() {
            rt.release_handle_immediate(fn_handle);
            unsafe { (&mut *rt.host_fn_buckets.get())[bucket_idx].free_ops.push(op_id) };
            return unsafe { set_native_error(err, "Out of memory initializing HostFunction") };
        }
    }

    let fn_val = rt.read_handle(fn_handle).unwrap();
    let Ok(weak_val) = rt.vm_mut().alloc_weak_ref(fn_val) else {
        rt.release_handle_immediate(fn_handle);
        unsafe { (&mut *rt.host_fn_buckets.get())[bucket_idx].free_ops.push(op_id) };
        return unsafe { set_native_error(err, "Out of memory tracking HostFunction") };
    };
    let weak_root = rt.pin_root_sync(weak_val);

    unsafe {
        (&mut *rt.host_fn_buckets.get())[bucket_idx].slots[op_id as usize] = Some(HostFnSlot {
            call_fn,
            guard: CppOwnerGuard::new(user_data, destroy_fn),
            weak: weak_root,
            external_bytes: 0,
        });
    }
    rt.on_weak_resource_added();

    unsafe { *out = fn_handle };
    IBEX_JSI_OK
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn ibex_jsi_host_function_create(
    rt: *mut IbexJsiRuntime,
    name_prop: IbexJsiHandle,
    param_count: u32,
    user_data: *mut c_void,
    call_fn: Option<IbexJsiHostFnCall>,
    destroy_fn: Option<IbexJsiDestroyFn>,
    out: *mut IbexJsiHandle,
    err: *mut IbexJsiError,
) -> u32 {
    if rt.is_null() || out.is_null() || call_fn.is_none() {
        return unsafe { set_native_error(err, "Invalid argument to host_function_create") };
    }
    let rt = unsafe { &*rt };
    let name_str = rt
        .read_handle(name_prop)
        .map(|v| propname_to_utf8(rt.vm_ref(), v))
        .unwrap_or_default();
    create_host_function_named(
        rt,
        &name_str,
        param_count,
        user_data,
        call_fn.unwrap(),
        destroy_fn,
        out,
        err,
    )
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn ibex_jsi_fast_host_function_create_atom_raw(
    rt: *mut IbexJsiRuntime,
    encoded_atom: u32,
    param_count: u32,
    user_data: *mut c_void,
    call_fn: Option<IbexJsiHostFnCall>,
    destroy_fn: Option<IbexJsiDestroyFn>,
    out_raw: *mut u64,
    err: *mut IbexJsiError,
) -> u32 {
    if rt.is_null() || out_raw.is_null() || call_fn.is_none() {
        return unsafe {
            set_native_error(err, "Invalid argument to fast_host_function_create_atom_raw")
        };
    }
    let rt = unsafe { &*rt };
    let call_fn = call_fn.unwrap();
    if rt.sink.has_pending()
        || rt.vm_ref().heap.major_gcs != rt.last_major_gc.get()
        || rt.weak_sweep_due()
    {
        rt.drain_released_handles();
    }

    // Copy short ASCII/UTF-8 atom names onto the stack to avoid per-call heap String allocation.
    let mut stack_buf = [0u8; 64];
    let mut heap_name = String::new();
    let name_str: &str = if encoded_atom != 0 {
        let vm = rt.vm_ref();
        let atom = encoded_atom - 1;
        let s = if let Some(sid) = vm.roots.atoms.symbol_for_atom(atom) {
            vm.symbols.description(sid).unwrap_or("")
        } else {
            vm.roots.atoms.get_str(atom)
        };
        if s.len() <= stack_buf.len() {
            stack_buf[..s.len()].copy_from_slice(s.as_bytes());
            unsafe { std::str::from_utf8_unchecked(&stack_buf[..s.len()]) }
        } else {
            heap_name.push_str(s);
            &heap_name
        }
    } else {
        ""
    };

    let (bucket_idx, mod_id, op_id) = match alloc_host_fn_bucket_slot(rt) {
        Some(slot) => slot,
        None => {
            if rt.try_reclaim_before_oom()
                && let Some(slot) = alloc_host_fn_bucket_slot(rt)
            {
                slot
            } else {
                return unsafe { set_native_error(err, "Too many live HostFunctions") };
            }
        }
    };

    let inline_len = param_count.min(u16::MAX as u32) as u16;
    // Fast fused nursery path: reuse cached atom string cell and allocate NativeFnCell + WeakRefCell in one bump.
    if param_count <= u16::MAX as u32 {
        let vm = rt.vm_mut();
        let cached_name = if encoded_atom == 0 {
            Some(vm.roots.empty_str).filter(|p| !p.is_null())
        } else {
            let atom = encoded_atom - 1;
            if vm.roots.atoms.symbol_for_atom(atom).is_none() {
                vm.get_atom_str_cell(atom).ok()
            } else {
                None
            }
        };
        if let Some(name_ptr) = cached_name
            && !vm.heap.gc_stress
            && !vm.heap.is_poisoned()
            && !vm.heap.remembered_overflow
            && vm.state.nursery_ptr == vm.heap.nursery_ptr
        {
            let fn_sz = ibex_heap::align8(std::mem::size_of::<ibex_heap::NativeFnCell>()) as u32;
            let wr_sz = ibex_heap::align8(std::mem::size_of::<ibex_heap::WeakRefCell>()) as u32;
            let total_sz = fn_sz + wr_sz;
            let off = vm.state.nursery_ptr;
            if let Some(next) = off.checked_add(total_sz)
                && next <= vm.state.nursery_end
            {
                vm.state.nursery_ptr = next;
                vm.heap.nursery_ptr = next;
                let fn_ptr = HeapPtr32::new(off);
                let wr_ptr = HeapPtr32::new(off + fn_sz);
                let fproto = vm.roots.intrinsics.function_proto;
                let wr_proto = vm.roots.intrinsics.weakref_proto;
                let packed = ((mod_id as u32) << 16) | ((op_id & 0x7FFF) as u32);
                unsafe {
                    let base = vm.state.cage_base;
                    let fcell = base.add(off as usize) as *mut ibex_heap::NativeFnCell;
                    (*fcell).header = CellHeader::new(
                        CellKind::NativeFn,
                        0,
                        inline_len,
                        ibex_vm::builtins::BuiltinId::InvokeExternalNative as u32,
                    );
                    (*fcell).proto = fproto;
                    (*fcell).bound_cap = packed;
                    (*fcell).props = HeapPtr32::NULL;
                    (*fcell).name_str = name_ptr;

                    let wr = base.add((off + fn_sz) as usize) as *mut ibex_heap::WeakRefCell;
                    (*wr).header = CellHeader::new(CellKind::WeakRef, 0, 0, 0);
                    (*wr).proto = wr_proto;
                    (*wr).target = SmallValue::from_object(fn_ptr);
                    (*wr).props = HeapPtr32::NULL;
                    (*wr).pad = 0;
                }
                let weak_root = vm.pin_host_root(Value::from_object(wr_ptr), 0);
                unsafe {
                    (&mut *rt.host_fn_buckets.get())[bucket_idx].slots[op_id as usize] =
                        Some(HostFnSlot {
                            call_fn,
                            guard: CppOwnerGuard::new(user_data, destroy_fn),
                            weak: weak_root,
                            external_bytes: 0,
                        });
                }
                let next_weak = rt.live_weak_resources.get().saturating_add(1);
                if next_weak < rt.weak_sweep_threshold.get() && !rt.external_pressure_due() {
                    rt.live_weak_resources.set(next_weak);
                    unsafe { *out_raw = Value::from_object(fn_ptr).raw() };
                } else {
                    let saved = vm.push_root(Value::from_object(fn_ptr));
                    rt.on_weak_resource_added();
                    let live_raw = rt.vm_ref().root_at(saved).raw();
                    rt.vm_mut().pop_roots(saved);
                    unsafe { *out_raw = live_raw };
                }
                return IBEX_JSI_OK;
            }
        }
    }
    let fn_ptr =
        match alloc_external_native_fn_with_length(rt.vm_mut(), name_str, mod_id, op_id, inline_len)
        {
            Ok(p) => p,
            Err(_) => {
                if rt.try_reclaim_before_oom()
                    && let Ok(p) = alloc_external_native_fn_with_length(
                        rt.vm_mut(),
                        name_str,
                        mod_id,
                        op_id,
                        inline_len,
                    )
                {
                    p
                } else {
                    unsafe { (&mut *rt.host_fn_buckets.get())[bucket_idx].free_ops.push(op_id) };
                    return unsafe { set_native_error(err, "Out of memory allocating HostFunction") };
                }
            }
        };

    let vm = rt.vm_mut();
    let saved = vm.push_root(Value::from_object(fn_ptr));

    if param_count > u16::MAX as u32 {
        let len_atom = vm.roots.atoms.intern("length");
        let p = vm.root_at(saved).as_ptr().unwrap();
        if put_own_prop_with_attrs(
            vm,
            p,
            len_atom,
            Value::from_f64(param_count as f64),
            PROP_CONFIGURABLE,
        )
        .is_err()
        {
            vm.pop_roots(saved);
            unsafe { (&mut *rt.host_fn_buckets.get())[bucket_idx].free_ops.push(op_id) };
            return unsafe { set_native_error(err, "Out of memory initializing HostFunction") };
        }
    }

    let fn_val = vm.root_at(saved);
    let Ok(weak_val) = vm.alloc_weak_ref(fn_val) else {
        vm.pop_roots(saved);
        unsafe { (&mut *rt.host_fn_buckets.get())[bucket_idx].free_ops.push(op_id) };
        return unsafe { set_native_error(err, "Out of memory tracking HostFunction") };
    };
    let weak_root = rt.pin_root_sync(weak_val);

    unsafe {
        (&mut *rt.host_fn_buckets.get())[bucket_idx].slots[op_id as usize] = Some(HostFnSlot {
            call_fn,
            guard: CppOwnerGuard::new(user_data, destroy_fn),
            weak: weak_root,
            external_bytes: 0,
        });
    }
    rt.on_weak_resource_added();
    let live_raw = rt.vm_ref().root_at(saved).raw();
    rt.vm_mut().pop_roots(saved);

    unsafe { *out_raw = live_raw };
    IBEX_JSI_OK
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn ibex_jsi_host_function_create_atom(
    rt: *mut IbexJsiRuntime,
    encoded_atom: u32,
    param_count: u32,
    user_data: *mut c_void,
    call_fn: Option<IbexJsiHostFnCall>,
    destroy_fn: Option<IbexJsiDestroyFn>,
    out: *mut IbexJsiHandle,
    err: *mut IbexJsiError,
) -> u32 {
    if rt.is_null() || out.is_null() || call_fn.is_none() {
        return unsafe { set_native_error(err, "Invalid argument to host_function_create_atom") };
    }
    let rt = unsafe { &*rt };
    let name_str = if encoded_atom != 0 {
        atom_to_utf8_string(rt.vm_ref(), encoded_atom - 1)
    } else {
        String::new()
    };
    create_host_function_named(
        rt,
        &name_str,
        param_count,
        user_data,
        call_fn.unwrap(),
        destroy_fn,
        out,
        err,
    )
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn ibex_jsi_function_is_host(
    rt: *const IbexJsiRuntime,
    func: IbexJsiHandle,
) -> bool {
    if rt.is_null() {
        return false;
    }
    let rt = unsafe { &*rt };
    let Some(val) = rt.read_handle(func) else {
        return false;
    };
    find_host_fn_slot(rt, val).is_some()
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn ibex_jsi_function_get_host_data(
    rt: *const IbexJsiRuntime,
    func: IbexJsiHandle,
) -> *mut c_void {
    if rt.is_null() {
        return ptr::null_mut();
    }
    let rt = unsafe { &*rt };
    let Some(val) = rt.read_handle(func) else {
        return ptr::null_mut();
    };
    let Some((b_idx, op_id)) = find_host_fn_slot(rt, val) else {
        return ptr::null_mut();
    };
    let buckets = unsafe { &*rt.host_fn_buckets.get() };
    buckets[b_idx].slots[op_id as usize]
        .as_ref()
        .map_or(ptr::null_mut(), |s| s.guard.ptr)
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn ibex_jsi_function_call(
    rt: *mut IbexJsiRuntime,
    func: IbexJsiHandle,
    this_val: IbexJsiValue,
    args: *const IbexJsiValue,
    count: usize,
    out: *mut IbexJsiValue,
    err: *mut IbexJsiError,
) -> u32 {
    if rt.is_null() || out.is_null() || (args.is_null() && count != 0) {
        return unsafe { set_native_error(err, "Invalid argument to function_call") };
    }
    let rt = unsafe { &*rt };
    let Some(callee) = rt.read_handle(func) else {
        return unsafe { set_native_error(err, "Invalid function handle") };
    };
    let receiver = rt.unbox_value(this_val);
    let res = if count <= 8 {
        let mut stack_args = [Value::UNDEFINED; 8];
        if count > 0 {
            let slice = unsafe { std::slice::from_raw_parts(args, count) };
            for (dst, &a) in stack_args.iter_mut().zip(slice.iter()) {
                *dst = rt.unbox_value(a);
            }
        }
        rt.vm_mut()
            .call_value(callee, receiver, &stack_args[..count])
    } else {
        let mut js_args = Vec::with_capacity(count);
        let slice = unsafe { std::slice::from_raw_parts(args, count) };
        for &a in slice {
            js_args.push(rt.unbox_value(a));
        }
        rt.vm_mut().call_value(callee, receiver, &js_args)
    };
    match res {
        Ok(v) => {
            let boxed = rt.box_value(v);
            if rt.weak_sweep_due() {
                rt.maybe_sweep_weak_resources(false);
            }
            unsafe { *out = boxed };
            IBEX_JSI_OK
        }
        Err(js_err) => unsafe { set_js_error(rt, err, js_err) },
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn ibex_jsi_function_call_ctor(
    rt: *mut IbexJsiRuntime,
    func: IbexJsiHandle,
    args: *const IbexJsiValue,
    count: usize,
    out: *mut IbexJsiValue,
    err: *mut IbexJsiError,
) -> u32 {
    if rt.is_null() || out.is_null() || (args.is_null() && count != 0) {
        return unsafe { set_native_error(err, "Invalid argument to function_call_ctor") };
    }
    let rt = unsafe { &*rt };
    let Some(ctor) = rt.read_handle(func) else {
        return unsafe { set_native_error(err, "Invalid constructor handle") };
    };
    let res = if count <= 8 {
        let mut stack_args = [Value::UNDEFINED; 8];
        if count > 0 {
            let slice = unsafe { std::slice::from_raw_parts(args, count) };
            for (dst, &a) in stack_args.iter_mut().zip(slice.iter()) {
                *dst = rt.unbox_value(a);
            }
        }
        construct_value(rt.vm_mut(), ctor, &stack_args[..count])
    } else {
        let mut js_args = Vec::with_capacity(count);
        let slice = unsafe { std::slice::from_raw_parts(args, count) };
        for &a in slice {
            js_args.push(rt.unbox_value(a));
        }
        construct_value(rt.vm_mut(), ctor, &js_args)
    };
    match res {
        Ok(v) => {
            let boxed = rt.box_value(v);
            if rt.weak_sweep_due() {
                rt.maybe_sweep_weak_resources(false);
            }
            unsafe { *out = boxed };
            IBEX_JSI_OK
        }
        Err(js_err) => unsafe { set_js_error(rt, err, js_err) },
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn ibex_jsi_fast_create_error_raw(
    rt: *mut IbexJsiRuntime,
    error_kind: u32,
    msg_raw: u64,
    out_raw: *mut u64,
    err: *mut IbexJsiError,
) -> u32 {
    let rt = unsafe { &*rt };
    let vm = rt.vm_mut();
    let (name, proto, msg_val) = match error_kind {
        0 => ("Error", vm.roots.intrinsics.error_proto, Value(msg_raw)),
        1 => {
            let saved = vm.push_root(Value(msg_raw));
            let proto = lookup_global_error_proto(vm, "EvalError");
            let msg_val = vm.root_at(saved);
            vm.pop_roots(saved);
            ("EvalError", proto, msg_val)
        }
        2 => ("RangeError", vm.roots.intrinsics.range_error_proto, Value(msg_raw)),
        3 => ("ReferenceError", vm.roots.intrinsics.reference_error_proto, Value(msg_raw)),
        4 => ("SyntaxError", vm.roots.intrinsics.syntax_error_proto, Value(msg_raw)),
        5 => ("TypeError", vm.roots.intrinsics.type_error_proto, Value(msg_raw)),
        6 => {
            let saved = vm.push_root(Value(msg_raw));
            let proto = lookup_global_error_proto(vm, "URIError");
            let msg_val = vm.root_at(saved);
            vm.pop_roots(saved);
            ("URIError", proto, msg_val)
        }
        _ => ("Error", vm.roots.intrinsics.error_proto, Value(msg_raw)),
    };
    if vm.roots.active_frames == 0
        && msg_val.is_string()
        && let Some(mptr) = msg_val.as_ptr()
    {
            let raw_m = vm.heap.ptr_to_raw(mptr);
            let hdr = unsafe { *raw_m.cast::<CellHeader>() };
            if hdr.kind() == Some(CellKind::StringInline)
                && (hdr.flags() & ibex_heap::FLAG_TWO_BYTE) == 0
            {
                let blen = unsafe { (*raw_m.cast::<ibex_heap::StringInlineCell>()).byte_len as usize };
                if blen <= 128 {
                    let mbytes = unsafe {
                        std::slice::from_raw_parts(
                            raw_m.add(std::mem::size_of::<ibex_heap::StringInlineCell>()),
                            blen,
                        )
                    };
                    let is_ascii = (hdr.flags() & ibex_heap::FLAG_STR_ASCII) != 0
                        || ibex_vm::string::is_all_ascii(mbytes);
                    if is_ascii {
                        let mut stack_buf = [0u8; 160];
                        let nbytes = name.as_bytes();
                        let mut slen = nbytes.len();
                        stack_buf[..slen].copy_from_slice(nbytes);
                        if blen > 0 {
                            stack_buf[slen] = b':';
                            stack_buf[slen + 1] = b' ';
                            slen += 2;
                            stack_buf[slen..slen + blen].copy_from_slice(mbytes);
                            slen += blen;
                        }
                        // Fused single-nursery-bump fast path for `Error` (`error_kind == 0`) once
                        // the 4-slot shape (`@error`, `name`, `message`, `stack`) has been cached.
                        if error_kind == 0 {
                            let cached_shape = rt.error_obj_shape.get();
                            let name_atom = rt.error_name_atom.get();
                            if cached_shape != 0
                                && !vm.heap.gc_stress
                                && !vm.heap.is_poisoned()
                                && !vm.heap.remembered_overflow
                                && vm.state.nursery_ptr == vm.heap.nursery_ptr
                                && let Some(&name_ptr) = vm.roots.atoms.cells.get(name_atom as usize)
                                && !name_ptr.is_null()
                            {
                                let str_sz = ibex_heap::string_inline_size(slen) as u32;
                                let obj_sz = (std::mem::size_of::<ObjectCell>() + 4 * 4) as u32;
                                let total = str_sz + obj_sz;
                                let off = vm.state.nursery_ptr;
                                let next = off.wrapping_add(total);
                                if next >= off && next <= vm.state.nursery_end {
                                    vm.state.nursery_ptr = next;
                                    vm.heap.nursery_ptr = next;
                                    let base = vm.state.cage_base;
                                    let stack_ptr = HeapPtr32::new(off);
                                    let obj_off = off + str_sz;
                                    let obj_ptr = HeapPtr32::new(obj_off);
                                    unsafe {
                                        let sc = base.add(off as usize)
                                            as *mut ibex_heap::StringInlineCell;
                                        (*sc).header = CellHeader::new(
                                            CellKind::StringInline,
                                            ibex_heap::FLAG_STR_ASCII,
                                            0,
                                            slen as u32,
                                        );
                                        (*sc).hash = 0;
                                        (*sc).byte_len = slen as u32;
                                        ptr::copy_nonoverlapping(
                                            stack_buf.as_ptr(),
                                            base.add(
                                                off as usize
                                                    + std::mem::size_of::<
                                                        ibex_heap::StringInlineCell,
                                                    >(),
                                            ),
                                            slen,
                                        );
                                        let oc = base.add(obj_off as usize) as *mut ObjectCell;
                                        (*oc).header =
                                            CellHeader::new(CellKind::Object, 0, 4, cached_shape);
                                        (*oc).overflow = HeapPtr32::NULL;
                                        (*oc).proto = proto;
                                        let slots = base.add(
                                            obj_off as usize + std::mem::size_of::<ObjectCell>(),
                                        ) as *mut SmallValue;
                                        *slots.add(0) = SmallValue::TRUE;
                                        *slots.add(1) = SmallValue::from_string(name_ptr);
                                        *slots.add(2) = SmallValue::from_string(mptr);
                                        *slots.add(3) = SmallValue::from_string(stack_ptr);
                                    }
                                    unsafe { *out_raw = Value::from_object(obj_ptr).raw() };
                                    return IBEX_JSI_OK;
                                }
                            }
                        }
                        let saved = vm.push_root(msg_val);
                        if let Ok(obj) = alloc_object_with_proto(vm, proto, 4) {
                            let r_obj = vm.push_root(Value::from_object(obj));
                            let a_err = rt.error_brand_atom.get();
                            let _ = put_own_prop_unchecked(
                                vm,
                                vm.root_at(r_obj).as_ptr().unwrap(),
                                a_err,
                                Value::TRUE,
                            );
                            let name_res = if error_kind == 0 {
                                vm.get_atom_str_cell(rt.error_name_atom.get())
                            } else {
                                // SAFETY: `nbytes` is a static ASCII error name literal.
                                unsafe { vm.alloc_pure_ascii_fast(nbytes) }
                            };
                            if let Ok(ns) = name_res {
                                let cur_obj = vm.root_at(r_obj).as_ptr().unwrap();
                                let _ = put_own_prop_with_attrs(
                                    vm,
                                    cur_obj,
                                    vm.wk.name,
                                    Value::from_string(ns),
                                    ibex_vm::shape::PROP_NON_ENUM,
                                );
                            }
                            let cur_obj = vm.root_at(r_obj).as_ptr().unwrap();
                            let live_msg = vm.root_at(saved);
                            let _ = put_own_prop_with_attrs(
                                vm,
                                cur_obj,
                                vm.wk.message,
                                live_msg,
                                ibex_vm::shape::PROP_NON_ENUM,
                            );
                            // SAFETY: `stack_buf[..slen]` combines ASCII `nbytes` and verified ASCII `mbytes`.
                            if let Ok(ss) = unsafe { vm.alloc_pure_ascii_fast(&stack_buf[..slen]) } {
                                let cur_obj = vm.root_at(r_obj).as_ptr().unwrap();
                                let _ = put_own_prop_with_attrs(
                                    vm,
                                    cur_obj,
                                    vm.wk.stack,
                                    Value::from_string(ss),
                                    ibex_vm::shape::PROP_NON_ENUM,
                                );
                            }
                            let res = vm.root_at(r_obj);
                            if error_kind == 0
                                && rt.error_obj_shape.get() == 0
                                && let Some(p) = res.as_ptr()
                            {
                                let oc = unsafe { &*(vm.heap.ptr_to_raw(p) as *const ObjectCell) };
                                let sid = oc.header.extra;
                                if oc.header.aux() == 4
                                    && oc.overflow.is_null()
                                    && sid != 0
                                    && !vm.shapes.is_dict(sid)
                                {
                                    rt.error_obj_shape.set(sid);
                                }
                            }
                            vm.pop_roots(saved);
                            unsafe { *out_raw = res.raw() };
                            return IBEX_JSI_OK;
                        }
                        vm.pop_roots(saved);
                    }
                }
            }
    }
    let msg = propname_to_utf8(vm, msg_val);
    let val = vm.make_error_with_proto(proto, name, &msg);
    let _ = err;
    unsafe { *out_raw = val.raw() };
    IBEX_JSI_OK
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn ibex_jsi_create_error(
    rt: *mut IbexJsiRuntime,
    error_kind: u32,
    msg_str: IbexJsiHandle,
    out: *mut IbexJsiValue,
    err: *mut IbexJsiError,
) -> u32 {
    if rt.is_null() || out.is_null() {
        return unsafe { set_native_error(err, "Invalid argument to create_error") };
    }
    let rt = unsafe { &*rt };
    let msg = rt
        .read_handle(msg_str)
        .map(|v| propname_to_utf8(rt.vm_ref(), v))
        .unwrap_or_default();
    let vm = rt.vm_mut();
    let (name, proto) = match error_kind {
        0 => ("Error", vm.roots.intrinsics.error_proto),
        1 => ("EvalError", lookup_global_error_proto(vm, "EvalError")),
        2 => ("RangeError", vm.roots.intrinsics.range_error_proto),
        3 => ("ReferenceError", vm.roots.intrinsics.reference_error_proto),
        4 => ("SyntaxError", vm.roots.intrinsics.syntax_error_proto),
        5 => ("TypeError", vm.roots.intrinsics.type_error_proto),
        6 => ("URIError", lookup_global_error_proto(vm, "URIError")),
        _ => ("Error", vm.roots.intrinsics.error_proto),
    };
    let val = vm.make_error_with_proto(proto, name, &msg);
    unsafe { *out = rt.box_value(val) };
    IBEX_JSI_OK
}

fn lookup_global_error_proto(vm: &mut Vm, ctor_name: &str) -> ibex_value::HeapPtr32 {
    let g = Value::from_object(vm.roots.intrinsics.global_obj);
    let ctor_atom = vm.roots.atoms.intern(ctor_name);
    let ctor = get_prop_by_atom(vm, g, ctor_atom);
    if ctor.is_object() {
        let proto_atom = vm.roots.atoms.intern("prototype");
        let p = get_prop_by_atom(vm, ctor, proto_atom);
        if let Some(ptr) = p.as_ptr().filter(|_| p.is_object()) {
            return ptr;
        }
    }
    vm.roots.intrinsics.error_proto
}

pub type IbexJsiFastExtCallFn = unsafe extern "C" fn(
    ctx: *mut c_void,
    vm_state: *mut c_void,
    bound_cap: u32,
    this_raw: u64,
    args: *const u64,
    argc: u32,
    out_status: *mut i32,
) -> u64;

#[unsafe(no_mangle)]
pub unsafe extern "C" fn ibex_jsi_set_fast_ext_call(
    rt: *mut IbexJsiRuntime,
    fn_ptr: Option<IbexJsiFastExtCallFn>,
    ctx: *mut c_void,
) -> u32 {
    if rt.is_null() {
        return u32::MAX;
    }
    let rt = unsafe { &*rt };
    let Some(func) = fn_ptr else {
        // SAFETY: Clearing the hook installs no function pointer or context.
        unsafe { rt.vm_mut().set_fast_ext_call(0, None, ptr::null_mut()) };
        return u32::MAX;
    };
    let mod_id = {
        let buckets = unsafe { &mut *rt.host_fn_buckets.get() };
        if buckets.is_empty() {
            let id = register_external_native(rt.vm_mut(), BUCKET_TRAMPOLINES[0]);
            buckets.push(HostFnBucket {
                mod_id: id,
                slots: Vec::new(),
                free_ops: Vec::new(),
            });
            id
        } else {
            buckets[0].mod_id
        }
    };
    let vm_fn: ibex_vm::abi::IbexFastExtFn = unsafe { std::mem::transmute(func) };
    // SAFETY: Caller (`IbexRuntime`) keeps `ctx` valid until cleared in `~IbexRuntime` and
    // follows the `IbexFastExtFn` C-ABI contract.
    unsafe { rt.vm_mut().set_fast_ext_call(mod_id, Some(vm_fn), ctx) };
    mod_id as u32
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn ibex_jsi_record_fast_ext_js_error(
    rt: *mut IbexJsiRuntime,
    js_err: IbexJsiValue,
) {
    if rt.is_null() {
        return;
    }
    let rt = unsafe { &*rt };
    let val = rt.unbox_value(js_err);
    release_c_value_if_handle(rt, js_err);
    let vm = rt.vm_mut();
    let depth = vm.roots.handles.len();
    vm.state.nursery_ptr = vm.heap.nursery_ptr;
    let _ = vm.settle_fast_ext_call(depth, Err(val));
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn ibex_jsi_record_fast_ext_native_error(
    rt: *mut IbexJsiRuntime,
    msg: *const std::ffi::c_char,
    len: usize,
) {
    if rt.is_null() {
        return;
    }
    let rt = unsafe { &*rt };
    let text = if msg.is_null() || len == 0 {
        std::borrow::Cow::Borrowed("Exception in HostFunction")
    } else {
        let bytes = unsafe { std::slice::from_raw_parts(msg.cast::<u8>(), len) };
        String::from_utf8_lossy(bytes)
    };
    let vm = rt.vm_mut();
    let depth = vm.roots.handles.len();
    let exc = vm.make_error_with_proto(vm.roots.intrinsics.error_proto, "Error", &text);
    vm.state.nursery_ptr = vm.heap.nursery_ptr;
    let _ = vm.settle_fast_ext_call(depth, Err(exc));
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn ibex_jsi_finish_fast_ext_slow(rt: *mut IbexJsiRuntime) -> bool {
    if rt.is_null() {
        return false;
    }
    let rt = unsafe { &*rt };
    let vm = rt.vm_mut();
    let depth = vm.roots.handles.len();
    vm.state.nursery_ptr = vm.heap.nursery_ptr;
    let _ = vm.settle_fast_ext_call(depth, Ok(Value::UNDEFINED));
    vm.state.status != ibex_vm::abi::DISPATCH_OK
}
