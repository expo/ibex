//! Single audited descriptor-driven SEAM ABI v3 native C-leaf dispatcher (`LLP 0020.027 §3.2`).
//!
//! Used by both `ibex-standalone-aot-rt` (`ibex build --aot`) and Rust host embedders so there is
//! ONE shared implementation of SEAM ABI v3 security & trap invariants:
//! - Poisoned heap & pre-envelope deadline check,
//! - EPT-enforced TypedArray/Bytes/StrSlice/SlabView extraction (`vm.heap.ept.resolve_buffer_rw/ro`),
//! - `vm.locked_down` + 3-hop pristine frozen prototype chain + bootstrap descriptor identity,
//! - Per-parameter aligned dummy storage for zero-length views + element-count passing for TypedArrays,
//! - Half-open host byte-range overlap check throwing `RangeError("ibex-ts trap: aliased mutable buffer")`,
//! - Flat POD `Value<T>` struct extraction via `read_own_slot` only + GC-rooted return materialization,
//! - 4-mode `IbxBudget` containment with status-9 timeout-beats-`RangeError` priority and verbatim `*out_trap_msg`,
//! - Per-VM storage (`Vm::host_seam_registry`), 15-bit `op_id` cap (`<= 32,767`), fail-closed `IBS0` safety.
//!
//! @ref LLP 0020.027#32-single-audited-dispatcher-cratesibex-seamsrcc_leafrs — shared SEAM v3 C-leaf dispatcher

use core::ffi::{CStr, c_char, c_void};
use std::alloc::{Layout, alloc_zeroed, dealloc};
use std::time::Instant;

use ibex_heap::{
    ArrayBufferCell, CellHeader, CellKind, FLAG_EXTERNAL, FLAG_FROZEN, FLAG_IMMUTABLE_PROTO,
    FLAG_NON_EXTENSIBLE, FLAG_OBJ_NON_CONFIG, FLAG_REMEMBERED, NativeFnCell, ObjectCell,
    TypedArrayCell, TypedArrayKind,
};
use ibex_value::{HeapPtr32, Value};
use ibex_vm::bigint::{BigIntVal, alloc_bigint, read_bigint};
use ibex_vm::builtins::BuiltinId;
use ibex_vm::descriptor::{freeze_object, read_accessor_pair};
use ibex_vm::object::{
    alloc_object_with_proto, put_own_prop_unchecked, put_own_prop_with_attrs, read_own_slot,
};
use ibex_vm::shape::PROP_ACCESSOR;
use ibex_vm::typed_array::is_typed_array_detached;
use ibex_vm::{
    Vm, alloc_external_native_method, register_external_native, register_named_external_native,
};

use crate::as_ascii_str;

/// Maximum flattened operations across all installed C leaves (strict 15-bit `NativeFnCell` `op_id`).
pub const MAX_C_LEAF_OPS: usize = 32_767;
/// Maximum byte size of a flat POD `Value<T>` struct crossing SEAM ABI v3.
pub const MAX_SEAM_POD_BYTES: usize = 4_096;
/// Current SEAM C-ABI descriptor version (matches `IBX_SEAM_ABI_VERSION`).
pub const IBX_SEAM_C_ABI_VERSION: u32 = 3;

const TA_ALLOWED_FLAGS: u32 = FLAG_REMEMBERED | FLAG_FROZEN | FLAG_IMMUTABLE_PROTO;
const AB_WRITE_ALLOWED_FLAGS: u32 = FLAG_EXTERNAL | FLAG_REMEMBERED;
const AB_READ_ALLOWED_FLAGS: u32 =
    FLAG_EXTERNAL | FLAG_REMEMBERED | FLAG_FROZEN | FLAG_IMMUTABLE_PROTO;
const POD_ALLOWED_FLAGS: u32 =
    FLAG_REMEMBERED | FLAG_FROZEN | FLAG_IMMUTABLE_PROTO | FLAG_NON_EXTENSIBLE | FLAG_OBJ_NON_CONFIG;
const IBX_DEADLINE_CHUNK: u64 = 65_536;

/// C-ABI type tag matching `emit_seam_c.rs`.
#[repr(u8)]
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
pub enum IbxSeamCTypeKind {
    Void = 0,
    Bool = 1,
    I32 = 2,
    U32 = 3,
    I53 = 4,
    I64 = 5,
    U64 = 6,
    F64 = 7,
    TaU8 = 8,
    TaI8 = 9,
    TaU16 = 10,
    TaI16 = 11,
    TaU32 = 12,
    TaI32 = 13,
    TaF32 = 14,
    TaF64 = 15,
    TaI64 = 16,
    TaU64 = 17,
    Bytes = 18,
    StrSlice = 19,
    SlabView = 20,
    PodStruct = 21,
}

impl IbxSeamCTypeKind {
    fn from_u8(v: u8) -> Option<Self> {
        match v {
            0 => Some(Self::Void),
            1 => Some(Self::Bool),
            2 => Some(Self::I32),
            3 => Some(Self::U32),
            4 => Some(Self::I53),
            5 => Some(Self::I64),
            6 => Some(Self::U64),
            7 => Some(Self::F64),
            8 => Some(Self::TaU8),
            9 => Some(Self::TaI8),
            10 => Some(Self::TaU16),
            11 => Some(Self::TaI16),
            12 => Some(Self::TaU32),
            13 => Some(Self::TaI32),
            14 => Some(Self::TaF32),
            15 => Some(Self::TaF64),
            16 => Some(Self::TaI64),
            17 => Some(Self::TaU64),
            18 => Some(Self::Bytes),
            19 => Some(Self::StrSlice),
            20 => Some(Self::SlabView),
            21 => Some(Self::PodStruct),
            _ => None,
        }
    }

    fn ta_spec(self) -> Option<(TypedArrayKind, usize)> {
        match self {
            Self::TaU8 | Self::Bytes | Self::StrSlice | Self::SlabView => {
                Some((TypedArrayKind::Uint8, 1))
            }
            Self::TaI8 => Some((TypedArrayKind::Int8, 1)),
            Self::TaU16 => Some((TypedArrayKind::Uint16, 2)),
            Self::TaI16 => Some((TypedArrayKind::Int16, 2)),
            Self::TaU32 => Some((TypedArrayKind::Uint32, 4)),
            Self::TaI32 => Some((TypedArrayKind::Int32, 4)),
            Self::TaF32 => Some((TypedArrayKind::Float32, 4)),
            Self::TaF64 => Some((TypedArrayKind::Float64, 8)),
            Self::TaI64 => Some((TypedArrayKind::BigInt64, 8)),
            Self::TaU64 => Some((TypedArrayKind::BigUint64, 8)),
            _ => None,
        }
    }

    fn scalar_size_align(self) -> Option<(usize, usize)> {
        match self {
            Self::Bool => Some((1, 1)),
            Self::I32 | Self::U32 => Some((4, 4)),
            Self::I53 | Self::I64 | Self::U64 | Self::F64 => Some((8, 8)),
            _ => None,
        }
    }
}

#[repr(C)]
#[derive(Copy, Clone)]
pub struct IbxSeamCBuf {
    pub ptr: *mut u8,
    pub len: u32,
}

#[repr(C)]
#[derive(Copy, Clone)]
pub union IbxSeamCArg {
    pub b: u8,
    pub i32_v: i32,
    pub u32_v: u32,
    pub i64_v: i64,
    pub u64_v: u64,
    pub f64_v: f64,
    pub buf: IbxSeamCBuf,
    pub pod_ptr: *mut c_void,
}

impl Default for IbxSeamCArg {
    fn default() -> Self {
        Self { u64_v: 0 }
    }
}

#[repr(C)]
pub struct IbxBudget {
    pub fuel: u64,
    pub timed_out: u8,
    pub refill: Option<extern "C" fn(*mut c_void, *mut u64, u64) -> u8>,
    pub ctx: *mut c_void,
}

/// Uniform C11 trampoline signature emitted by `emit_seam_c.rs`.
pub type IbxSeamCThunk = unsafe extern "C" fn(
    args: *const IbxSeamCArg,
    ret_out: *mut IbxSeamCArg,
    budget: *mut IbxBudget,
    out_trap_msg: *mut *const c_char,
) -> u32;

#[repr(C)]
pub struct IbxSeamCPodField {
    pub name: *const c_char,
    pub kind: u8,
    pub byte_offset: u32,
}

#[repr(C)]
pub struct IbxSeamCPodDesc {
    pub byte_size: u32,
    pub byte_align: u32,
    pub num_fields: u32,
    pub fields: *const IbxSeamCPodField,
}

#[repr(C)]
pub struct IbxSeamCParamDesc {
    pub kind: u8,
    pub is_written: u8,
    pub pod_desc: *const IbxSeamCPodDesc,
}

#[repr(C)]
pub struct IbxSeamCFnDesc {
    pub name: *const c_char,
    pub thunk: IbxSeamCThunk,
    pub num_params: u32,
    pub params: *const IbxSeamCParamDesc,
    pub ret_kind: u8,
    pub ret_pod_desc: *const IbxSeamCPodDesc,
}

#[repr(C)]
pub struct IbxSeamCLeafDesc {
    pub stem: *const c_char,
    pub content_hash: u64,
    pub abi_version: u32,
    pub is_t0: u8,
    pub num_fns: u32,
    pub fns: *const IbxSeamCFnDesc,
}

struct RefillCtx {
    deadline: Instant,
    reserve: u64,
    total_granted: u64,
    unlimited_fuel: bool,
    deadline_hit: bool,
    fuel_hit: bool,
}

extern "C" fn ibx_budget_refill(ctx_ptr: *mut c_void, fuel_ptr: *mut u64, needed: u64) -> u8 {
    if ctx_ptr.is_null() || fuel_ptr.is_null() {
        return 0;
    }
    let ctx = unsafe { &mut *(ctx_ptr as *mut RefillCtx) };
    let fuel = unsafe { &mut *fuel_ptr };
    let deficit = needed.saturating_sub(*fuel);
    if Instant::now() >= ctx.deadline {
        ctx.deadline_hit = true;
        return 0;
    }
    if !ctx.unlimited_fuel && ctx.reserve < deficit {
        let rem = ctx.reserve;
        ctx.reserve = 0;
        ctx.total_granted = ctx.total_granted.saturating_add(rem);
        *fuel = fuel.saturating_add(rem);
        ctx.fuel_hit = true;
        return 0;
    }
    let want = IBX_DEADLINE_CHUNK.max(deficit);
    let grant = if ctx.unlimited_fuel {
        want
    } else {
        let g = want.min(ctx.reserve);
        ctx.reserve -= g;
        g
    };
    ctx.total_granted = ctx.total_granted.saturating_add(grant);
    *fuel = fuel.saturating_add(grant);
    1
}

#[derive(Copy, Clone)]
struct OpEntry {
    fn_desc: *const IbxSeamCFnDesc,
}

struct CLeafRegistry {
    ops: Vec<OpEntry>,
    mod_id: u16,
    /// Bitmask of intrinsic TypedArray kinds (`U8=1, I32=2, F64=4`) already proved pristine
    /// while `vm.locked_down == true` (GC-safe because only the bitmask is cached, never `HeapPtr32`).
    pristine_intrinsic_mask: u8,
}

/// Owned aligned zeroed scratch buffer for POD structs exceeding inline stack scratch.
struct AlignedScratch {
    ptr: *mut u8,
    layout: Layout,
}

impl AlignedScratch {
    fn new_zeroed(size: usize, align: usize) -> Option<Self> {
        let eff_size = size.max(1);
        let eff_align = align.max(1);
        if eff_size > MAX_SEAM_POD_BYTES || !eff_align.is_power_of_two() || eff_align > 64 {
            return None;
        }
        let layout = Layout::from_size_align(eff_size, eff_align).ok()?;
        let ptr = unsafe { alloc_zeroed(layout) };
        if ptr.is_null() {
            return None;
        }
        Some(Self { ptr, layout })
    }
}

impl Drop for AlignedScratch {
    fn drop(&mut self) {
        unsafe { dealloc(self.ptr, self.layout) };
    }
}

/// Install one or more static C-ABI SEAM v3 leaf descriptors onto `vm` (fail-closed on `IBS0`
/// snapshot saving since positional `op_id`s are registered anonymously).
///
/// # Safety
/// Every non-null descriptor pointer in `leaves` (and all transitively referenced C strings,
/// param/fn/POD arrays, and thunk function pointers) must remain valid and immutable for at least
/// the lifetime of `vm`.
pub unsafe fn install_c_leaves(
    vm: &mut Vm,
    leaves: &[*const IbxSeamCLeafDesc],
) -> Result<(), Value> {
    unsafe { install_c_leaves_inner(vm, None, leaves) }
}

/// Same as [`install_c_leaves`], registering under an explicit `'static` dispatcher name (which
/// should include a manifest digest when `IBS0` snapshot restoration is desired).
///
/// # Safety
/// Same lifetime contract as [`install_c_leaves`].
pub unsafe fn install_c_leaves_named(
    vm: &mut Vm,
    dispatcher_name: &'static str,
    leaves: &[*const IbxSeamCLeafDesc],
) -> Result<(), Value> {
    unsafe { install_c_leaves_inner(vm, Some(dispatcher_name), leaves) }
}

unsafe fn install_c_leaves_inner(
    vm: &mut Vm,
    dispatcher_name: Option<&'static str>,
    leaves: &[*const IbxSeamCLeafDesc],
) -> Result<(), Value> {
    if leaves.is_empty() {
        return Ok(());
    }
    if vm.memory_exhausted() {
        vm.state.status = ibex_vm::abi::DISPATCH_OOM;
        return Err(Value::UNDEFINED);
    }
    let global_obj = vm.roots.intrinsics.global_obj;
    if global_obj.is_null() {
        return Err(vm.make_type_error("cannot install SEAM leaf: globalThis is null"));
    }
    let g_hdr = unsafe { *(vm.heap.ptr_to_raw(global_obj) as *const CellHeader) };
    if g_hdr.kind() != Some(CellKind::Object) {
        return Err(vm.make_type_error("cannot install SEAM leaf: globalThis is not an object"));
    }

    // Obtain or create the per-VM registry.
    let mod_id = if let Some(reg) = vm
        .host_seam_registry
        .as_ref()
        .and_then(|b| b.downcast_ref::<CLeafRegistry>())
    {
        reg.mod_id
    } else {
        let mid = match dispatcher_name {
            Some(name) => register_named_external_native(vm, name, dispatch_c_leaves),
            None => register_external_native(vm, dispatch_c_leaves),
        };
        vm.host_seam_registry = Some(Box::new(CLeafRegistry {
            ops: Vec::new(),
            mod_id: mid,
            pristine_intrinsic_mask: 0,
        }));
        mid
    };

    for &leaf_ptr in leaves {
        if leaf_ptr.is_null() {
            return Err(vm.make_type_error("SEAM C leaf descriptor pointer is null"));
        }
        let leaf = unsafe { &*leaf_ptr };
        if leaf.abi_version != IBX_SEAM_C_ABI_VERSION {
            return Err(vm.make_type_error(&format!(
                "SEAM C leaf ABI version mismatch: expected {IBX_SEAM_C_ABI_VERSION}, got {}",
                leaf.abi_version
            )));
        }
        if leaf.stem.is_null() {
            return Err(vm.make_type_error("SEAM C leaf stem is null"));
        }
        let stem = unsafe { CStr::from_ptr(leaf.stem) }
            .to_str()
            .map_err(|_| vm.make_type_error("SEAM C leaf stem is not valid UTF-8"))?;
        let dispatch_name = format!("__ibx_leaf${stem}");
        let hash_hex = format!("{:016x}", leaf.content_hash);

        let a_ns = vm.try_intern_atom(&dispatch_name).map_err(|_| Value::UNDEFINED)?;
        let g_hdr_now = unsafe { *(vm.heap.ptr_to_raw(global_obj) as *const CellHeader) };
        if let Some(existing_desc) = vm.shapes.lookup(g_hdr_now.extra, a_ns) {
            if (existing_desc.attrs & PROP_ACCESSOR) == 0 {
                let ex_v = read_own_slot(vm, global_obj, existing_desc.slot);
                if let Some(ex_ptr) = ex_v.as_ptr()
                    && !ex_ptr.is_null()
                    && let Ok(a_hash_chk) = vm.try_intern_atom("hash")
                {
                    let ex_hdr = unsafe { *(vm.heap.ptr_to_raw(ex_ptr) as *const CellHeader) };
                    if ex_hdr.kind() == Some(CellKind::Object)
                        && let Some(hv) = read_own_data_prop(vm, ex_ptr, ex_hdr.extra, a_hash_chk)
                        && as_ascii_str(vm, hv) == Some(hash_hex.as_str())
                    {
                        continue;
                    }
                }
            }
            return Err(
                vm.make_type_error("SEAM leaf namespace already installed with different module hash")
            );
        }
        if g_hdr_now.is_frozen_cell() || (g_hdr_now.flags() & FLAG_NON_EXTENSIBLE) != 0 {
            return Err(
                vm.make_type_error("cannot install SEAM leaf on frozen/non-extensible globalThis")
            );
        }

        let num_fns = leaf.num_fns as usize;
        if num_fns > 0 && leaf.fns.is_null() {
            return Err(vm.make_type_error("SEAM C leaf fns pointer is null"));
        }
        let fns_slice = if num_fns == 0 {
            &[]
        } else {
            unsafe { core::slice::from_raw_parts(leaf.fns, num_fns) }
        };

        // Pre-validate capacity against the strict 15-bit `op_id` limit (LLP 0020.027 §3.2).
        let base_op = {
            let Some(reg) = vm
                .host_seam_registry
                .as_mut()
                .and_then(|b| b.downcast_mut::<CLeafRegistry>())
            else {
                return Err(vm.make_type_error("missing SEAM leaf registry"));
            };
            if reg.ops.len().saturating_add(num_fns) > MAX_C_LEAF_OPS {
                return Err(vm.make_type_error(&format!(
                    "SEAM C leaf op count exceeds 15-bit limit ({MAX_C_LEAF_OPS})"
                )));
            }
            let base = reg.ops.len();
            for f in fns_slice {
                reg.ops.push(OpEntry { fn_desc: f as *const IbxSeamCFnDesc });
            }
            base
        };

        let mut scope = vm.root_scope();
        let fns_cap = (num_fns.max(1) as u16).min(64);
        let fns_ptr = alloc_object_with_proto(scope.vm(), HeapPtr32::NULL, fns_cap)
            .map_err(|_| Value::UNDEFINED)?;
        let h_fns = scope.root(Value::from_object(fns_ptr));
        for (i, f) in fns_slice.iter().enumerate() {
            if f.name.is_null() {
                return Err(scope.vm().make_type_error("SEAM C leaf function name is null"));
            }
            let fname = unsafe { CStr::from_ptr(f.name) }
                .to_str()
                .map_err(|_| scope.vm().make_type_error("SEAM C leaf fn name is not UTF-8"))?;
            let op_id = (base_op + i) as u16;
            let fn_ptr = alloc_external_native_method(scope.vm(), fname, mod_id, op_id)
                .map_err(|_| Value::UNDEFINED)?;
            let h_fn = scope.root(Value::from_object(fn_ptr));
            let fn_live = scope.get_ptr(h_fn);
            seal_leaf_cell(scope.vm(), fn_live);
            let atom = scope.vm().try_intern_atom(fname).map_err(|_| Value::UNDEFINED)?;
            let fns_live = scope.get_ptr(h_fns);
            let fn_val = scope.get(h_fn);
            put_own_prop_unchecked(scope.vm(), fns_live, atom, fn_val)
                .map_err(|_| Value::UNDEFINED)?;
        }
        let fns_live = scope.get_ptr(h_fns);
        seal_leaf_cell(scope.vm(), fns_live);

        let ns_ptr = alloc_object_with_proto(scope.vm(), HeapPtr32::NULL, 2)
            .map_err(|_| Value::UNDEFINED)?;
        let h_ns = scope.root(Value::from_object(ns_ptr));
        let hash_ptr = scope.vm().alloc_str(&hash_hex).map_err(|_| Value::UNDEFINED)?;
        let h_hash = scope.root(Value::from_string(hash_ptr));
        let a_hash = scope.vm().try_intern_atom("hash").map_err(|_| Value::UNDEFINED)?;
        let a_fns = scope.vm().try_intern_atom("fns").map_err(|_| Value::UNDEFINED)?;
        let ns_live = scope.get_ptr(h_ns);
        let hash_val = scope.get(h_hash);
        put_own_prop_unchecked(scope.vm(), ns_live, a_hash, hash_val)
            .map_err(|_| Value::UNDEFINED)?;
        let ns_live = scope.get_ptr(h_ns);
        let fns_val = scope.get(h_fns);
        put_own_prop_unchecked(scope.vm(), ns_live, a_fns, fns_val)
            .map_err(|_| Value::UNDEFINED)?;
        let ns_live = scope.get_ptr(h_ns);
        seal_leaf_cell(scope.vm(), ns_live);

        let g_live = scope.vm().roots.intrinsics.global_obj;
        let ns_val = scope.get(h_ns);
        put_own_prop_with_attrs(scope.vm(), g_live, a_ns, ns_val, 0)
            .map_err(|_| Value::UNDEFINED)?;
        scope.vm().invalidate_all_pics();
    }
    Ok(())
}

fn dispatch_c_leaves(vm: &mut Vm, _this: Value, args: &[Value], op_id: u16) -> Result<Value, Value> {
    if vm.memory_exhausted() {
        vm.state.status = ibex_vm::abi::DISPATCH_OOM;
        return Err(Value::UNDEFINED);
    }
    let Some(decline) = args.first().copied() else {
        return Err(vm.make_type_error("invalid native leaf invocation"));
    };
    let fn_desc_ptr = {
        let Some(reg) = vm
            .host_seam_registry
            .as_ref()
            .and_then(|b| b.downcast_ref::<CLeafRegistry>())
        else {
            return Err(vm.make_type_error("SEAM leaf registry not initialized on VM"));
        };
        let Some(entry) = reg.ops.get(op_id as usize) else {
            return Err(vm.make_type_error("invalid native leaf invocation"));
        };
        entry.fn_desc
    };
    let fdesc = unsafe { &*fn_desc_ptr };
    let num_params = fdesc.num_params as usize;
    if args.len() < num_params + 1 {
        return Ok(decline);
    }
    let params = if num_params == 0 {
        &[]
    } else {
        if fdesc.params.is_null() {
            return Ok(decline);
        }
        unsafe { core::slice::from_raw_parts(fdesc.params, num_params) }
    };

    // Pre-envelope deadline check before touching any JS objects.
    if let Some(dl) = vm.deadline()
        && Instant::now() >= dl
    {
        let _ = vm.charge_runtime_fuel(0);
        return Err(Value::UNDEFINED);
    }

    let needs_lockdown = params.iter().any(|p| {
        matches!(
            IbxSeamCTypeKind::from_u8(p.kind),
            Some(
                IbxSeamCTypeKind::TaU8
                    | IbxSeamCTypeKind::TaI8
                    | IbxSeamCTypeKind::TaU16
                    | IbxSeamCTypeKind::TaI16
                    | IbxSeamCTypeKind::TaU32
                    | IbxSeamCTypeKind::TaI32
                    | IbxSeamCTypeKind::TaF32
                    | IbxSeamCTypeKind::TaF64
                    | IbxSeamCTypeKind::TaI64
                    | IbxSeamCTypeKind::TaU64
                    | IbxSeamCTypeKind::Bytes
                    | IbxSeamCTypeKind::StrSlice
                    | IbxSeamCTypeKind::SlabView
                    | IbxSeamCTypeKind::PodStruct
            )
        )
    });
    if needs_lockdown && !vm.locked_down {
        return Ok(decline);
    }

    // Stack fast-path storage for up to 32 parameters (zero heap allocation on normal hot calls).
    let mut stack_args = [IbxSeamCArg::default(); 32];
    let mut heap_args: Vec<IbxSeamCArg> = if num_params > 32 {
        vec![IbxSeamCArg::default(); num_params]
    } else {
        Vec::new()
    };
    let c_args: &mut [IbxSeamCArg] = if num_params > 32 {
        &mut heap_args[..num_params]
    } else {
        &mut stack_args[..num_params]
    };

    let mut stack_dummies = [0u64; 32];
    let mut heap_dummies: Vec<u64> = if num_params > 32 {
        vec![0u64; num_params]
    } else {
        Vec::new()
    };
    let dummies: &mut [u64] = if num_params > 32 {
        &mut heap_dummies[..num_params]
    } else {
        &mut stack_dummies[..num_params]
    };

    let mut stack_ranges = [(0usize, 0usize, false); 32];
    let mut heap_ranges: Vec<(usize, usize, bool)> = Vec::new();
    let mut num_ranges = 0usize;
    let mut pod_scratches: Vec<AlignedScratch> = Vec::new();

    for (idx, p) in params.iter().enumerate() {
        let Some(kind) = IbxSeamCTypeKind::from_u8(p.kind) else {
            return Ok(decline);
        };
        let v = args[idx + 1];
        match kind {
            IbxSeamCTypeKind::Bool => {
                let Some(b) = v.as_bool() else {
                    return Ok(decline);
                };
                c_args[idx] = IbxSeamCArg { b: u8::from(b) };
            }
            IbxSeamCTypeKind::I32 => {
                let Some(x) = extract_exact_i32(v) else {
                    return Ok(decline);
                };
                c_args[idx] = IbxSeamCArg { i32_v: x };
            }
            IbxSeamCTypeKind::U32 => {
                let Some(x) = extract_exact_u32(v) else {
                    return Ok(decline);
                };
                c_args[idx] = IbxSeamCArg { u32_v: x };
            }
            IbxSeamCTypeKind::I53 => {
                let Some(x) = extract_exact_i53(v) else {
                    return Ok(decline);
                };
                c_args[idx] = IbxSeamCArg { i64_v: x };
            }
            IbxSeamCTypeKind::I64 => {
                let Some(x) = extract_exact_i64(vm, v) else {
                    return Ok(decline);
                };
                c_args[idx] = IbxSeamCArg { i64_v: x };
            }
            IbxSeamCTypeKind::U64 => {
                let Some(x) = extract_exact_u64(vm, v) else {
                    return Ok(decline);
                };
                c_args[idx] = IbxSeamCArg { u64_v: x };
            }
            IbxSeamCTypeKind::F64 => {
                let Some(x) = v.as_f64() else {
                    return Ok(decline);
                };
                c_args[idx] = IbxSeamCArg { f64_v: x };
            }
            IbxSeamCTypeKind::PodStruct => {
                if p.pod_desc.is_null() {
                    return Ok(decline);
                }
                let pd = unsafe { &*p.pod_desc };
                let Some(scratch) =
                    AlignedScratch::new_zeroed(pd.byte_size as usize, pd.byte_align as usize)
                else {
                    return Ok(decline);
                };
                if !extract_pod_into_scratch(vm, v, pd, scratch.ptr)? {
                    return Ok(decline);
                }
                c_args[idx] = IbxSeamCArg {
                    pod_ptr: scratch.ptr as *mut c_void,
                };
                pod_scratches.push(scratch);
            }
            other => {
                let Some((ta_kind, elem_size)) = other.ta_spec() else {
                    return Ok(decline);
                };
                let Some(expected_proto) = resolve_pristine_ta_proto_cached(vm, ta_kind) else {
                    return Ok(decline);
                };
                let writable = p.is_written != 0;
                let dummy_ptr = &mut dummies[idx] as *mut u64;
                let Some((ptr, elem_len, rng_s, rng_e)) =
                    extract_ta_raw(vm, v, ta_kind, expected_proto, elem_size, writable, dummy_ptr)
                else {
                    return Ok(decline);
                };
                c_args[idx] = IbxSeamCArg {
                    buf: IbxSeamCBuf { ptr, len: elem_len },
                };
                if rng_s < rng_e {
                    if num_ranges < 32 {
                        stack_ranges[num_ranges] = (rng_s, rng_e, writable);
                        num_ranges += 1;
                    } else {
                        if heap_ranges.is_empty() {
                            heap_ranges.extend_from_slice(&stack_ranges);
                        }
                        heap_ranges.push((rng_s, rng_e, writable));
                    }
                }
            }
        }
    }

    // Half-open host byte-range overlap check: writable overlap THROWS RangeError (never declines!).
    let ranges: &[(usize, usize, bool)] = if !heap_ranges.is_empty() {
        &heap_ranges
    } else {
        &stack_ranges[..num_ranges]
    };
    for i in 0..ranges.len() {
        let (s1, e1, w1) = ranges[i];
        for &(s2, e2, w2) in &ranges[(i + 1)..] {
            if (w1 || w2) && s1 < e2 && s2 < e1 {
                if vm.charge_runtime_fuel(0).is_err() {
                    return Err(Value::UNDEFINED);
                }
                return Err(vm.make_range_error("ibex-ts trap: aliased mutable buffer"));
            }
        }
    }

    // Prepare return slot (including aligned scratch for flat POD struct returns).
    let Some(ret_kind) = IbxSeamCTypeKind::from_u8(fdesc.ret_kind) else {
        return Ok(decline);
    };
    let mut ret_out = IbxSeamCArg::default();
    let _ret_pod_scratch: Option<AlignedScratch> = if ret_kind == IbxSeamCTypeKind::PodStruct {
        if fdesc.ret_pod_desc.is_null() {
            return Ok(decline);
        }
        let pd = unsafe { &*fdesc.ret_pod_desc };
        let Some(scratch) =
            AlignedScratch::new_zeroed(pd.byte_size as usize, pd.byte_align as usize)
        else {
            return Ok(decline);
        };
        ret_out = IbxSeamCArg {
            pod_ptr: scratch.ptr as *mut c_void,
        };
        Some(scratch)
    } else {
        None
    };

    // 4-mode `IbxBudget` containment (unlimited, fuel-only, deadline-only, combined).
    let rem_fuel = vm.fuel_remaining();
    let unlimited_fuel = rem_fuel == u64::MAX;
    let deadline = vm.deadline();
    let mut refill_ctx = RefillCtx {
        deadline: deadline.unwrap_or_else(Instant::now),
        reserve: 0,
        total_granted: 0,
        unlimited_fuel,
        deadline_hit: false,
        fuel_hit: false,
    };
    let mut budget = IbxBudget {
        fuel: 0,
        timed_out: 0,
        refill: None,
        ctx: core::ptr::null_mut(),
    };
    let budget_ptr: *mut IbxBudget = if let Some(dl) = deadline {
        let chunk0 = if unlimited_fuel {
            IBX_DEADLINE_CHUNK
        } else {
            rem_fuel.min(IBX_DEADLINE_CHUNK)
        };
        refill_ctx.deadline = dl;
        refill_ctx.reserve = if unlimited_fuel { 0 } else { rem_fuel - chunk0 };
        refill_ctx.total_granted = chunk0;
        budget.fuel = chunk0;
        budget.refill = Some(ibx_budget_refill);
        budget.ctx = (&mut refill_ctx as *mut RefillCtx) as *mut c_void;
        &mut budget
    } else if !unlimited_fuel {
        refill_ctx.total_granted = rem_fuel;
        budget.fuel = rem_fuel;
        &mut budget
    } else {
        core::ptr::null_mut()
    };

    let mut trap_msg: *const c_char = core::ptr::null();
    let st = unsafe { (fdesc.thunk)(c_args.as_ptr(), &mut ret_out, budget_ptr, &mut trap_msg) };
    drop(pod_scratches);

    let spent = refill_ctx.total_granted.saturating_sub(budget.fuel);
    if st == 9 {
        if refill_ctx.deadline_hit {
            let _ = vm.charge_runtime_fuel(0);
        } else {
            let _ = vm.charge_runtime_fuel(rem_fuel.saturating_add(IBX_DEADLINE_CHUNK));
        }
        return Err(Value::UNDEFINED);
    }
    let settle_units = if unlimited_fuel { 0 } else { spent };
    if vm.charge_runtime_fuel(settle_units).is_err() {
        return Err(Value::UNDEFINED);
    }
    if st != 0 {
        return Err(raise_trap_error(vm, st, trap_msg));
    }

    unsafe {
        match ret_kind {
            IbxSeamCTypeKind::Void => Ok(Value::UNDEFINED),
            IbxSeamCTypeKind::Bool => Ok(Value::from_bool(ret_out.b != 0)),
            IbxSeamCTypeKind::I32 => Ok(Value::from_f64(ret_out.i32_v as f64)),
            IbxSeamCTypeKind::U32 => Ok(Value::from_f64(ret_out.u32_v as f64)),
            IbxSeamCTypeKind::I53 => Ok(Value::from_f64(ret_out.i64_v as f64)),
            IbxSeamCTypeKind::F64 => Ok(Value::from_f64(ret_out.f64_v)),
            IbxSeamCTypeKind::I64 => {
                alloc_bigint(vm, &BigIntVal::from_i64(ret_out.i64_v)).map_err(|_| Value::UNDEFINED)
            }
            IbxSeamCTypeKind::U64 => {
                alloc_bigint(vm, &BigIntVal::from_u64(ret_out.u64_v)).map_err(|_| Value::UNDEFINED)
            }
            IbxSeamCTypeKind::PodStruct => {
                let pd = &*fdesc.ret_pod_desc;
                materialize_pod_from_scratch(vm, pd, ret_out.pod_ptr as *const u8)
            }
            _ => Err(vm.make_type_error("invalid SEAM C leaf return kind")),
        }
    }
}

fn extract_pod_into_scratch(
    vm: &mut Vm,
    val: Value,
    pd: &IbxSeamCPodDesc,
    scratch: *mut u8,
) -> Result<bool, Value> {
    let Some((pod_ptr, pod_shape)) = extract_plain_pod_obj(vm, val) else {
        return Ok(false);
    };
    let num_fields = pd.num_fields as usize;
    if num_fields > 0 && pd.fields.is_null() {
        return Ok(false);
    }
    let fields = if num_fields == 0 {
        &[]
    } else {
        unsafe { core::slice::from_raw_parts(pd.fields, num_fields) }
    };
    let byte_size = pd.byte_size as usize;
    for fld in fields {
        if fld.name.is_null() {
            return Ok(false);
        }
        let Ok(fname) = unsafe { CStr::from_ptr(fld.name) }.to_str() else {
            return Ok(false);
        };
        let Some(fkind) = IbxSeamCTypeKind::from_u8(fld.kind) else {
            return Ok(false);
        };
        let Some((fsize, falign)) = fkind.scalar_size_align() else {
            return Ok(false);
        };
        let off = fld.byte_offset as usize;
        if off.checked_add(fsize).is_none_or(|e| e > byte_size) || !off.is_multiple_of(falign) {
            return Ok(false);
        }
        let atom = vm.try_intern_atom(fname).map_err(|_| Value::UNDEFINED)?;
        let Some(fv) = read_own_data_prop(vm, pod_ptr, pod_shape, atom) else {
            return Ok(false);
        };
        let dst = unsafe { scratch.add(off) };
        match fkind {
            IbxSeamCTypeKind::Bool => {
                let Some(b) = fv.as_bool() else { return Ok(false) };
                unsafe { *dst = u8::from(b) };
            }
            IbxSeamCTypeKind::I32 => {
                let Some(x) = extract_exact_i32(fv) else { return Ok(false) };
                unsafe { *(dst as *mut i32) = x };
            }
            IbxSeamCTypeKind::U32 => {
                let Some(x) = extract_exact_u32(fv) else { return Ok(false) };
                unsafe { *(dst as *mut u32) = x };
            }
            IbxSeamCTypeKind::I53 => {
                let Some(x) = extract_exact_i53(fv) else { return Ok(false) };
                unsafe { *(dst as *mut i64) = x };
            }
            IbxSeamCTypeKind::I64 => {
                let Some(x) = extract_exact_i64(vm, fv) else { return Ok(false) };
                unsafe { *(dst as *mut i64) = x };
            }
            IbxSeamCTypeKind::U64 => {
                let Some(x) = extract_exact_u64(vm, fv) else { return Ok(false) };
                unsafe { *(dst as *mut u64) = x };
            }
            IbxSeamCTypeKind::F64 => {
                let Some(x) = fv.as_f64() else { return Ok(false) };
                unsafe { *(dst as *mut f64) = x };
            }
            _ => return Ok(false),
        }
    }
    Ok(true)
}

fn materialize_pod_from_scratch(
    vm: &mut Vm,
    pd: &IbxSeamCPodDesc,
    scratch: *const u8,
) -> Result<Value, Value> {
    let num_fields = pd.num_fields as usize;
    let fields = if num_fields == 0 {
        &[]
    } else {
        unsafe { core::slice::from_raw_parts(pd.fields, num_fields) }
    };
    let byte_size = pd.byte_size as usize;
    let cap = (num_fields.max(1) as u16).min(64);
    let mut scope = vm.root_scope();
    let obj_proto = scope.vm().roots.intrinsics.object_proto;
    let obj_ptr = alloc_object_with_proto(scope.vm(), obj_proto, cap).map_err(|_| Value::UNDEFINED)?;
    let h_obj = scope.root(Value::from_object(obj_ptr));
    for fld in fields {
        let fname = unsafe { CStr::from_ptr(fld.name) }
            .to_str()
            .map_err(|_| Value::UNDEFINED)?;
        let fkind = IbxSeamCTypeKind::from_u8(fld.kind).ok_or(Value::UNDEFINED)?;
        let (fsize, falign) = fkind.scalar_size_align().ok_or(Value::UNDEFINED)?;
        let off = fld.byte_offset as usize;
        if off.checked_add(fsize).is_none_or(|e| e > byte_size) || !off.is_multiple_of(falign) {
            return Err(Value::UNDEFINED);
        }
        let src = unsafe { scratch.add(off) };
        let fv = match fkind {
            IbxSeamCTypeKind::Bool => Value::from_bool(unsafe { *src } != 0),
            IbxSeamCTypeKind::I32 => Value::from_f64(unsafe { *(src as *const i32) } as f64),
            IbxSeamCTypeKind::U32 => Value::from_f64(unsafe { *(src as *const u32) } as f64),
            IbxSeamCTypeKind::I53 => Value::from_f64(unsafe { *(src as *const i64) } as f64),
            IbxSeamCTypeKind::F64 => Value::from_f64(unsafe { *(src as *const f64) }),
            IbxSeamCTypeKind::I64 => {
                let v = unsafe { *(src as *const i64) };
                alloc_bigint(scope.vm(), &BigIntVal::from_i64(v)).map_err(|_| Value::UNDEFINED)?
            }
            IbxSeamCTypeKind::U64 => {
                let v = unsafe { *(src as *const u64) };
                alloc_bigint(scope.vm(), &BigIntVal::from_u64(v)).map_err(|_| Value::UNDEFINED)?
            }
            _ => return Err(Value::UNDEFINED),
        };
        let h_fv = scope.root(fv);
        let atom = scope.vm().try_intern_atom(fname).map_err(|_| Value::UNDEFINED)?;
        let obj_live = scope.get_ptr(h_obj);
        let fv_live = scope.get(h_fv);
        put_own_prop_unchecked(scope.vm(), obj_live, atom, fv_live)
            .map_err(|_| Value::UNDEFINED)?;
    }
    Ok(scope.get(h_obj))
}

fn raise_trap_error(vm: &mut Vm, status: u32, msg_ptr: *const c_char) -> Value {
    let raw = if msg_ptr.is_null() {
        "trap"
    } else {
        unsafe { CStr::from_ptr(msg_ptr) }.to_str().unwrap_or("trap")
    };
    let msg = format!("ibex-ts trap: {raw}");
    match status {
        1..=7 | 10..=12 => vm.make_range_error(&msg),
        _ => {
            let p = vm.roots.intrinsics.error_proto;
            vm.make_error_with_proto(p, "Error", &msg)
        }
    }
}

#[inline]
fn extract_exact_i32(val: Value) -> Option<i32> {
    let f = val.as_f64()?;
    if f.is_finite() && (-2_147_483_648.0..=2_147_483_647.0).contains(&f) && f.trunc() == f {
        Some(if f == 0.0 { 0 } else { f as i32 })
    } else {
        None
    }
}

#[inline]
fn extract_exact_u32(val: Value) -> Option<u32> {
    let f = val.as_f64()?;
    if f.is_finite() && (0.0..=4_294_967_295.0).contains(&f) && f.trunc() == f {
        Some(if f == 0.0 { 0 } else { f as u32 })
    } else {
        None
    }
}

#[inline]
fn extract_exact_i53(val: Value) -> Option<i64> {
    let f = val.as_f64()?;
    if f.is_finite()
        && (-9_007_199_254_740_991.0..=9_007_199_254_740_991.0).contains(&f)
        && f.trunc() == f
    {
        Some(if f == 0.0 { 0 } else { f as i64 })
    } else {
        None
    }
}

#[inline]
fn extract_exact_i64(vm: &Vm, val: Value) -> Option<i64> {
    if !val.is_bigint() {
        return None;
    }
    let ptr = val.as_ptr()?;
    if ptr.is_null() {
        return None;
    }
    read_bigint(vm, ptr).to_i64_exact()
}

#[inline]
fn extract_exact_u64(vm: &Vm, val: Value) -> Option<u64> {
    if !val.is_bigint() {
        return None;
    }
    let ptr = val.as_ptr()?;
    if ptr.is_null() {
        return None;
    }
    let bi = read_bigint(vm, ptr);
    if bi.neg || bi.limbs.len() > 2 {
        return None;
    }
    let lo = bi.limbs.first().copied().unwrap_or(0) as u64;
    let hi = bi.limbs.get(1).copied().unwrap_or(0) as u64;
    Some(lo | (hi << 32))
}

#[inline]
fn extract_plain_pod_obj(vm: &Vm, val: Value) -> Option<(HeapPtr32, u32)> {
    if !val.is_object() {
        return None;
    }
    let ptr = val.as_ptr()?;
    if ptr.is_null() {
        return None;
    }
    let raw = vm.heap.ptr_to_raw(ptr);
    let hdr = unsafe { *(raw as *const CellHeader) };
    if hdr.kind() != Some(CellKind::Object) || (hdr.flags() & !POD_ALLOWED_FLAGS) != 0 {
        return None;
    }
    let obj = unsafe { &*(raw as *const ObjectCell) };
    if obj.proto != vm.roots.intrinsics.object_proto {
        return None;
    }
    Some((ptr, hdr.extra))
}

#[inline]
fn read_own_data_prop(vm: &Vm, obj: HeapPtr32, shape: u32, atom: u32) -> Option<Value> {
    let desc = vm.shapes.lookup(shape, atom)?;
    if (desc.attrs & PROP_ACCESSOR) != 0 {
        return None;
    }
    Some(read_own_slot(vm, obj, desc.slot))
}

#[inline]
fn seal_leaf_cell(vm: &mut Vm, ptr: HeapPtr32) {
    freeze_object(vm, ptr);
    unsafe {
        (*(vm.heap.ptr_to_raw(ptr) as *mut CellHeader)).meta |= FLAG_IMMUTABLE_PROTO;
    }
}

fn ta_ctor_name(kind: TypedArrayKind) -> &'static str {
    match kind {
        TypedArrayKind::Uint8 => "Uint8Array",
        TypedArrayKind::Int8 => "Int8Array",
        TypedArrayKind::Uint8Clamped => "Uint8ClampedArray",
        TypedArrayKind::Int16 => "Int16Array",
        TypedArrayKind::Uint16 => "Uint16Array",
        TypedArrayKind::Int32 => "Int32Array",
        TypedArrayKind::Uint32 => "Uint32Array",
        TypedArrayKind::Float32 => "Float32Array",
        TypedArrayKind::Float64 => "Float64Array",
        TypedArrayKind::BigInt64 => "BigInt64Array",
        TypedArrayKind::BigUint64 => "BigUint64Array",
    }
}

fn lookup_intrinsic_ta_proto(vm: &mut Vm, kind: TypedArrayKind) -> Option<HeapPtr32> {
    match kind {
        TypedArrayKind::Uint8 => Some(vm.roots.intrinsics.uint8_array_proto),
        TypedArrayKind::Int32 => Some(vm.roots.intrinsics.int32_array_proto),
        TypedArrayKind::Float64 => Some(vm.roots.intrinsics.float64_array_proto),
        other => {
            let g = vm.roots.intrinsics.global_obj;
            if g.is_null() {
                return None;
            }
            let a_ctor = vm.try_intern_atom(ta_ctor_name(other)).ok()?;
            let a_proto = vm.try_intern_atom("prototype").ok()?;
            let g_hdr = unsafe { *(vm.heap.ptr_to_raw(g) as *const CellHeader) };
            if g_hdr.kind() != Some(CellKind::Object) {
                return None;
            }
            let desc = vm.shapes.lookup(g_hdr.extra, a_ctor)?;
            if (desc.attrs & PROP_ACCESSOR) != 0 {
                return None;
            }
            let ctor_v = read_own_slot(vm, g, desc.slot);
            if !ctor_v.is_object() {
                return None;
            }
            let ctor_p = ctor_v.as_ptr()?;
            let ctor_hdr = unsafe { *(vm.heap.ptr_to_raw(ctor_p) as *const CellHeader) };
            let props_p = match ctor_hdr.kind() {
                Some(CellKind::NativeFn) => unsafe {
                    (*(vm.heap.ptr_to_raw(ctor_p) as *const NativeFnCell)).props
                },
                Some(CellKind::Object) => ctor_p,
                _ => return None,
            };
            if props_p.is_null() {
                return None;
            }
            let p_hdr = unsafe { *(vm.heap.ptr_to_raw(props_p) as *const CellHeader) };
            let p_desc = vm.shapes.lookup(p_hdr.extra, a_proto)?;
            if (p_desc.attrs & PROP_ACCESSOR) != 0 {
                return None;
            }
            let proto_v = read_own_slot(vm, props_p, p_desc.slot);
            if !proto_v.is_object() {
                return None;
            }
            proto_v.as_ptr()
        }
    }
}

fn check_native_getter(
    vm: &Vm,
    obj: HeapPtr32,
    shape: u32,
    atom: u32,
    expected_name: &str,
) -> bool {
    let Some(desc) = vm.shapes.lookup(shape, atom) else {
        return false;
    };
    if (desc.attrs & PROP_ACCESSOR) == 0 {
        return false;
    }
    let pair = read_own_slot(vm, obj, desc.slot);
    let (getter, setter) = read_accessor_pair(vm, pair);
    if !setter.is_undefined() || !getter.is_object() {
        return false;
    }
    let Some(gp) = getter.as_ptr() else {
        return false;
    };
    if gp.is_null() {
        return false;
    }
    let raw = vm.heap.ptr_to_raw(gp);
    let hdr = unsafe { *(raw as *const CellHeader) };
    if hdr.kind() != Some(CellKind::NativeFn) {
        return false;
    }
    let nf = unsafe { &*(raw as *const NativeFnCell) };
    if nf.header.extra == BuiltinId::InvokeExternalNative as u32
        || nf.header.extra == BuiltinId::InvokeHostCap as u32
    {
        return false;
    }
    if nf.name_str.is_null() {
        return false;
    }
    as_ascii_str(vm, Value::from_string(nf.name_str)) == Some(expected_name)
}

fn check_subarray_method(vm: &Vm, obj: HeapPtr32, shape: u32, atom: u32) -> bool {
    let Some(desc) = vm.shapes.lookup(shape, atom) else {
        return false;
    };
    if (desc.attrs & PROP_ACCESSOR) != 0 {
        return false;
    }
    let v = read_own_slot(vm, obj, desc.slot);
    if !v.is_object() {
        return false;
    }
    let Some(p) = v.as_ptr() else {
        return false;
    };
    if p.is_null() {
        return false;
    }
    let raw = vm.heap.ptr_to_raw(p);
    let hdr = unsafe { *(raw as *const CellHeader) };
    hdr.kind() == Some(CellKind::NativeFn) && hdr.extra == BuiltinId::TypedArraySubarray as u32
}

fn resolve_pristine_ta_proto_cached(vm: &mut Vm, kind: TypedArrayKind) -> Option<HeapPtr32> {
    let bit = match kind {
        TypedArrayKind::Uint8 => 1u8,
        TypedArrayKind::Int32 => 2u8,
        TypedArrayKind::Float64 => 4u8,
        _ => 0u8,
    };
    if bit != 0
        && vm.locked_down
        && let Some(reg) = vm
            .host_seam_registry
            .as_ref()
            .and_then(|b| b.downcast_ref::<CLeafRegistry>())
        && (reg.pristine_intrinsic_mask & bit) != 0
    {
        return match kind {
            TypedArrayKind::Uint8 => Some(vm.roots.intrinsics.uint8_array_proto),
            TypedArrayKind::Int32 => Some(vm.roots.intrinsics.int32_array_proto),
            TypedArrayKind::Float64 => Some(vm.roots.intrinsics.float64_array_proto),
            _ => None,
        };
    }
    let proto = resolve_pristine_ta_proto(vm, kind)?;
    if bit != 0
        && vm.locked_down
        && let Some(reg) = vm
            .host_seam_registry
            .as_mut()
            .and_then(|b| b.downcast_mut::<CLeafRegistry>())
    {
        reg.pristine_intrinsic_mask |= bit;
    }
    Some(proto)
}

fn resolve_pristine_ta_proto(vm: &mut Vm, kind: TypedArrayKind) -> Option<HeapPtr32> {
    let expected_proto = lookup_intrinsic_ta_proto(vm, kind)?;
    if expected_proto.is_null() {
        return None;
    }
    let a_buffer = vm.try_intern_atom("buffer").ok()?;
    let a_byte_len = vm.try_intern_atom("byteLength").ok()?;
    let a_byte_off = vm.try_intern_atom("byteOffset").ok()?;
    let a_length = vm.try_intern_atom("length").ok()?;
    let a_subarray = vm.try_intern_atom("subarray").ok()?;
    let obj_proto = vm.roots.intrinsics.object_proto;

    let mut cur = expected_proto;
    let mut hops = 0u32;
    let mut saw_obj_proto = false;
    while !cur.is_null() && hops < 4 {
        let raw = vm.heap.ptr_to_raw(cur);
        let hdr = unsafe { *(raw as *const CellHeader) };
        if hdr.kind() != Some(CellKind::Object)
            || !hdr.is_frozen_cell()
            || !hdr.has_immutable_proto()
        {
            return None;
        }
        let shape = hdr.extra;
        let next = unsafe { (*(raw as *const ObjectCell)).proto };
        if cur == obj_proto {
            if !next.is_null() {
                return None;
            }
            for a in [a_buffer, a_byte_len, a_byte_off, a_length, a_subarray] {
                if vm.shapes.lookup(shape, a).is_some() {
                    return None;
                }
            }
            saw_obj_proto = true;
            break;
        } else if cur == expected_proto {
            for a in [a_buffer, a_byte_len, a_byte_off, a_length] {
                if vm.shapes.lookup(shape, a).is_some() {
                    return None;
                }
            }
            if vm.shapes.lookup(shape, a_subarray).is_some()
                && !check_subarray_method(vm, cur, shape, a_subarray)
            {
                return None;
            }
        } else {
            if next != obj_proto {
                return None;
            }
            if !check_native_getter(vm, cur, shape, a_buffer, "get buffer")
                || !check_native_getter(vm, cur, shape, a_byte_len, "get byteLength")
                || !check_native_getter(vm, cur, shape, a_byte_off, "get byteOffset")
                || !check_native_getter(vm, cur, shape, a_length, "get length")
                || !check_subarray_method(vm, cur, shape, a_subarray)
            {
                return None;
            }
        }
        cur = next;
        hops += 1;
    }
    saw_obj_proto.then_some(expected_proto)
}

#[inline]
fn extract_ta_raw(
    vm: &Vm,
    val: Value,
    expected_kind: TypedArrayKind,
    expected_proto: HeapPtr32,
    elem_size: usize,
    writable: bool,
    empty_dummy: *mut u64,
) -> Option<(*mut u8, u32, usize, usize)> {
    if !val.is_object() {
        return None;
    }
    let ptr = val.as_ptr()?;
    if ptr.is_null() {
        return None;
    }
    let raw = vm.heap.ptr_to_raw(ptr);
    let hdr = unsafe { *(raw as *const CellHeader) };
    if hdr.kind() != Some(CellKind::TypedArray) || hdr.aux() != (expected_kind as u16) {
        return None;
    }
    if (hdr.flags() & !TA_ALLOWED_FLAGS) != 0 {
        return None;
    }
    let ta = unsafe { &*(raw as *const TypedArrayCell) };
    if !ta.props.is_null() || ta.proto != expected_proto || is_typed_array_detached(vm, ta) {
        return None;
    }
    let start = ta.byte_offset as usize;
    let byte_len = ta.byte_len as usize;
    let end = start.checked_add(byte_len)?;
    let ept_handle = if !ta.buffer.is_null() {
        let ab_raw = vm.heap.ptr_to_raw(ta.buffer);
        let ab_hdr = unsafe { *(ab_raw as *const CellHeader) };
        if ab_hdr.kind() != Some(CellKind::ArrayBuffer) {
            return None;
        }
        let allowed_ab = if writable {
            AB_WRITE_ALLOWED_FLAGS
        } else {
            AB_READ_ALLOWED_FLAGS
        };
        if (ab_hdr.flags() & !allowed_ab) != 0 {
            return None;
        }
        let ab = unsafe { &*(ab_raw as *const ArrayBufferCell) };
        if !ab.props.is_null() || ab.ept_handle != ta.ept_handle {
            return None;
        }
        let ab_len = ab.header.extra as usize;
        if end > ab_len {
            return None;
        }
        ab.ept_handle
    } else {
        ta.ept_handle
    };
    if !byte_len.is_multiple_of(elem_size) {
        return None;
    }
    let elem_len = byte_len / elem_size;
    if elem_len > i32::MAX as usize
        || byte_len > u32::MAX as usize
        || byte_len > isize::MAX as usize
    {
        return None;
    }
    if byte_len == 0 {
        return Some((empty_dummy as *mut u8, 0, 0, 0));
    }
    let (base_ptr, backing_len) = if writable {
        vm.heap.ept.resolve_buffer_rw(ept_handle)?
    } else {
        let (p, l) = vm.heap.ept.resolve_buffer_ro(ept_handle)?;
        (p as *mut u8, l)
    };
    if base_ptr.is_null() || end > backing_len {
        return None;
    }
    let data_ptr = unsafe { base_ptr.add(start) };
    if elem_size > 1 && !(data_ptr as usize).is_multiple_of(elem_size) {
        return None;
    }
    let rng_s = data_ptr as usize;
    let rng_e = rng_s.checked_add(byte_len)?;
    Some((data_ptr, elem_len as u32, rng_s, rng_e))
}

#[cfg(test)]
#[path = "c_leaf_tests.rs"]
mod tests;
