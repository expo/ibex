//! Immutable `FeedbackSnapshot` unifying offline `.pgo` feedback (Arm A) and live `Pic4` /
//! `ShapeTable` state (Arm B) so the shared SSA optimizer never branches on which driver is running.
//!
//! @ref LLP 0029#2-core-architecture-one-shared-cratesibex-ssa-core-two-thin-drivers — unified FeedbackSnapshot

use ibex_aot::pgo_feedback::{IcFeedbackKind, PgoFeedback};
use ibex_vm::abi::{
    PIC_OWN_INLINE, PIC_OWN_OVERFLOW, PIC_PROTO_INLINE, PIC_PROTO_OVERFLOW, Pic4,
    SYNTH_SHAPE_STRING,
};
use ibex_vm::vm::Vm;
use std::collections::{HashMap, HashSet};

/// Observed feedback for a single inline cache slot (`ic_slot`) in one function.
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
pub enum IcHint {
    /// Monomorphic ordinary `ObjectCell` own inline slot (`shape_id != 0` in Arm B live JIT;
    /// `shape_id == 0` in Arm A offline PGO where runtime `Pic4` validation stays dynamic).
    MonoOwnInline { shape_id: u32, slot: u16 },
    /// Monomorphic ordinary `ObjectCell` own overflow slot (`obj->overflow[slot]`, used by `globalThis` & `Math`!).
    MonoOwnOverflow { shape_id: u32, ov_slot: u16 },
    /// Monomorphic string method call (`SYNTH_SHAPE_STRING` + clean `proto_mutation_epoch`).
    StringMethod { proto_mutation_epoch: u32 },
    /// Monomorphic global/proto property (e.g. `Math.imul` / `Math.floor`).
    ProtoMethod { proto_mutation_epoch: u32, builtin_id: u32 },
    /// Monomorphic same-module JS closure on an object's prototype (`C.prototype.m()`).
    ProtoJsMethod {
        recv_shape_id: u32,
        proto_mutation_epoch: u32,
        fn_id: u32,
    },
    /// Monomorphic own-slot NativeFn property (inline or overflow on `Math`, e.g. `Math.imul`, `Math.floor`, `Math.abs`, `Math.sqrt`!).
    OwnNativeFn {
        shape_id: u32,
        slot: u16,
        is_overflow: bool,
        builtin_id: u32,
    },
    /// Offline cardinality hint without baked `shape_id`.
    Cardinality(IcFeedbackKind),
}

/// Immutable per-function speculative feedback snapshot taken before SSA construction.
#[derive(Clone, Debug, Default)]
pub struct FeedbackSnapshot {
    pub fn_id: u32,
    pub proto_mutation_epoch: u32,
    pub shape_generation: u64,
    pub ic_hints: HashMap<u8, IcHint>,
    /// Monomorphic same-module callee `(call_pc) -> callee_fn_id`.
    pub mono_callees: HashMap<u32, u32>,
    /// Observed same-module closure `fn_id` inside caller's upvalue `uv_idx` (direct or via `UpvalCell`).
    /// Used for guarded speculative leaf inlining (`GuardClosureFn` + entry-fuel check)!
    pub upval_closures: HashMap<u8, u32>,
    /// Observed `NativeFnCell` builtin IDs inside caller's upvalue `uv_idx` (e.g. `const pow = Math.pow;` in d3-delaunay!).
    pub upval_natives: HashMap<u8, u32>,
    /// Observed TypedArray `kind` (`0=Uint8`, `5=Int32`, `6=Uint32`, `8=Float64`) for entry parameter `r`,
    /// `this` inline slot `slot`, or upvalue `uv` (`capture_live` inspects `nxt->regs`, `nxt->this_val`,
    /// and `nxt->closure`!). Enables LICM-hoisted `GuardTypedArray` + 3-insn raw buffer loads/stores!
    pub param_ta_kinds: HashMap<u8, u8>,
    pub this_slot_ta_kinds: HashMap<u16, u8>,
    pub upval_ta_kinds: HashMap<u8, u8>,
    /// Observed same-module closure `fn_id` passed as entry parameter `r` (e.g. `compare` callback
    /// in `quickselect(arr, k, left, right, compare)` -> `compareMinX`/`compareMinY`!).
    pub param_closures: HashMap<u8, u32>,
    /// Entry parameters observed to be 1-byte ASCII strings (`query` in MiniSearch `recurse`!).
    /// Enables pure `GuardInlineAsciiStr + InlineStrCharCode` specialization of `str[j]` (zero GC!).
    pub param_ascii_strs: HashSet<u8>,
    /// Observed `(shape_id, slot)` pairs whose current runtime value in `this` or entry params
    /// is an IEEE-754 number (`STAG_SMI | STAG_BOXED_DOUBLE`), enabling speculative numeric
    /// `GuardNum + F64Bin(Add)` on `c.a + c.b` without falsely speculating on string fields!
    pub num_obj_slots: HashSet<(u32, u16)>,
    /// Observed same-module `IcHint::MonoOwnInline` property slots inside the callees referenced by
    /// `upval_closures`, `param_closures`, or `ProtoJsMethod` hints (enables speculative inlining of
    /// property-reading helpers like `compareMinX`, `compareMinY`, `intersects`, `contains`, `_link`!).
    pub callee_ic_hints: HashMap<(u32, u8), IcHint>,
    /// True when compiled for a live realm (`shape_id` immediates valid for `shape_generation`).
    pub live_realm: bool,
}

impl FeedbackSnapshot {
    /// Build a snapshot from offline `.pgo` feedback (Arm A build-time `.o` driver).
    /// Never bakes live `shape_id`s — only cardinality & monomorphic callee IDs.
    pub fn from_pgo(fn_id: u32, pgo: &PgoFeedback) -> Self {
        let mut snap = Self {
            fn_id,
            proto_mutation_epoch: 0,
            shape_generation: 0,
            ic_hints: HashMap::new(),
            mono_callees: HashMap::new(),
            upval_closures: HashMap::new(),
            upval_natives: HashMap::new(),
            param_ta_kinds: HashMap::new(),
            this_slot_ta_kinds: HashMap::new(),
            upval_ta_kinds: HashMap::new(),
            param_closures: HashMap::new(),
            param_ascii_strs: HashSet::new(),
            num_obj_slots: HashSet::new(),
            callee_ic_hints: HashMap::new(),
            live_realm: false,
        };
        for (&(fid, slot), &kind) in pgo.ic_kinds.range((fn_id, 0)..=(fn_id, u8::MAX)) {
            if fid == fn_id {
                snap.ic_hints.insert(slot, IcHint::Cardinality(kind));
            }
        }
        for (&(caller, end_pc), &(callee, _hits)) in &pgo.mono_calls {
            if caller == fn_id {
                snap.mono_callees.insert(end_pc, callee);
            }
        }
        snap
    }

    /// Capture an immutable live snapshot from a running `Vm`'s `Pic4` table (Arm B runtime JIT).
    /// Rejects dictionary shapes (`Shape::is_dict`) from baked `shape_id` immediates (`LLP 0029` §3.4).
    pub fn capture_live(vm: &Vm, mod_id: u32, fn_id: u32) -> Self {
        let mut snap = Self {
            fn_id,
            proto_mutation_epoch: vm.shapes.proto_mutation_epoch,
            shape_generation: vm.shapes.shape_generation,
            ic_hints: HashMap::new(),
            mono_callees: HashMap::new(),
            upval_closures: HashMap::new(),
            upval_natives: HashMap::new(),
            param_ta_kinds: HashMap::new(),
            this_slot_ta_kinds: HashMap::new(),
            upval_ta_kinds: HashMap::new(),
            param_closures: HashMap::new(),
            param_ascii_strs: HashSet::new(),
            num_obj_slots: HashSet::new(),
            callee_ic_hints: HashMap::new(),
            live_realm: true,
        };
        let Some(m) = vm.modules.get(mod_id as usize) else {
            return snap;
        };
        let Some(pics) = m.ics_storage.get(fn_id as usize) else {
            return snap;
        };
        let cur_epoch = vm.shapes.proto_epoch & 0x00ff_ffff;
        for (slot_idx, pic) in pics.iter().enumerate() {
            if let Some(hint) = classify_live_pic(vm, pic, cur_epoch, snap.proto_mutation_epoch) {
                snap.ic_hints.insert(slot_idx as u8, hint);
            }
        }
        // Inspect the active frame's closure (when `vm.state.fp + 1` or `vm.state.fp` holds `fn_id`)
        // to record same-module closure upvalues for guarded speculative leaf inlining!
        // Note: `ibex_slow_jit_compile` is called right before entering `nxt = fp + 1`, so `nxt`
        // (`vm.state.fp.add(1)`) has `nxt->closure` set to the exact closure being invoked!
        if !vm.state.fp.is_null() && !vm.state.frames_end.is_null() {
            let nxt = unsafe { vm.state.fp.add(1) };
            let target_fp = if nxt < vm.state.frames_end && unsafe { (*nxt).fn_id } == fn_id {
                Some(nxt)
            } else if unsafe { (*vm.state.fp).fn_id } == fn_id {
                Some(vm.state.fp)
            } else {
                None
            };
            let cl_val = target_fp.map_or(0, |f| unsafe { (*f).closure.0 });
            let cage = vm.heap.cage_base();
            let cl_len = vm.heap.cage_len();
            // Helper: classify supported TypedArray kind (0=Uint8, 5=Int32, 6=Uint32, 8=Float64) from raw cage offset.
            let classify_ta_off = |off: usize| -> Option<u8> {
                if off != 0 && off + 24 <= cl_len {
                    let h = unsafe { *(cage.add(off) as *const ibex_heap::CellHeader) };
                    if h.kind() == Some(ibex_heap::CellKind::TypedArray) {
                        let k = h.aux() as u8;
                        if matches!(k, 0 | 5 | 6 | 8) {
                            return Some(k);
                        }
                    }
                }
                None
            };
            // Inspect `target_fp->regs[0..argc]` and `target_fp->this_val` slots for TypedArray hints!
            if let Some(tfp) = target_fp {
                let argc = unsafe { (*tfp).argc }.min(16) as usize;
                let fregs = unsafe { (*tfp).regs };
                if !fregs.is_null() {
                    for r in 0..argc {
                        let v = unsafe { *fregs.add(r) };
                        if (v & ibex_value::value_core::PTAG_MASK) == ibex_value::value_core::PTAG_OBJECT {
                            let off = (v as u32) as usize;
                            if let Some(k) = classify_ta_off(off) {
                                snap.param_ta_kinds.insert(r as u8, k);
                            } else if off != 0 && off + 24 <= cl_len {
                                let h = unsafe { *(cage.add(off) as *const ibex_heap::CellHeader) };
                                let cmod = unsafe { *(cage.add(off + 20) as *const u32) };
                                if h.kind() == Some(ibex_heap::CellKind::Closure) && cmod == mod_id {
                                    snap.param_closures.insert(r as u8, h.extra);
                                } else if h.kind() == Some(ibex_heap::CellKind::Object) {
                                    let icap = (h.aux() as usize).min(32);
                                    let sid = h.extra;
                                    if sid != 0 && off + 16 + icap * 4 <= cl_len {
                                        for sl in 0..icap {
                                            let sv = unsafe {
                                                *(cage.add(off + 16 + sl * 4) as *const ibex_value::SmallValue)
                                            };
                                            if matches!(sv.tag(), ibex_value::STAG_SMI | ibex_value::STAG_BOXED_DOUBLE) {
                                                snap.num_obj_slots.insert((sid, sl as u16));
                                            }
                                        }
                                    }
                                }
                            }
                        } else if (v & ibex_value::value_core::PTAG_MASK) == ibex_value::value_core::PTAG_STRING {
                            let off = (v as u32) as usize;
                            if off != 0 && off + 16 <= cl_len {
                                let h = unsafe { *(cage.add(off) as *const ibex_heap::CellHeader) };
                                let two_byte = (h.flags() & crate::abi::C_FLAG_TWO_BYTE) != 0;
                                if !two_byte
                                    && matches!(
                                        h.kind(),
                                        Some(ibex_heap::CellKind::StringInline | ibex_heap::CellKind::StringSlice)
                                    )
                                {
                                    snap.param_ascii_strs.insert(r as u8);
                                }
                            }
                        }
                    }
                }
                let tv = unsafe { (*tfp).this_val.0 };
                if (tv & ibex_value::value_core::PTAG_MASK) == ibex_value::value_core::PTAG_OBJECT {
                    let to = (tv as u32) as usize;
                    if to != 0 && to + 16 <= cl_len {
                        let th = unsafe { *(cage.add(to) as *const ibex_heap::CellHeader) };
                        if th.kind() == Some(ibex_heap::CellKind::Object) {
                            let icap = (th.aux() as usize).min(32);
                            if to + 16 + icap * 4 <= cl_len {
                                for sl in 0..icap {
                                    let sv = unsafe {
                                        *(cage.add(to + 16 + sl * 4) as *const ibex_value::SmallValue)
                                    };
                                    if sv.tag() == ibex_value::STAG_OBJECT
                                        && let Some(p) = sv.as_ptr()
                                        && let Some(k) = classify_ta_off(p.raw() as usize)
                                    {
                                        snap.this_slot_ta_kinds.insert(sl as u16, k);
                                    } else if matches!(sv.tag(), ibex_value::STAG_SMI | ibex_value::STAG_BOXED_DOUBLE)
                                        && th.extra != 0
                                    {
                                        snap.num_obj_slots.insert((th.extra, sl as u16));
                                    }
                                }
                            }
                        }
                    }
                }
            }
            if (cl_val & ibex_value::value_core::PTAG_MASK) == ibex_value::value_core::PTAG_OBJECT {
                let cl_off = (cl_val as u32) as usize;
                if cl_off != 0 && cl_off + 24 <= cl_len {
                    let hdr = unsafe { *(cage.add(cl_off) as *const ibex_heap::CellHeader) };
                    if hdr.kind() == Some(ibex_heap::CellKind::Closure) {
                        let nuv = (hdr.aux() as usize).min(32);
                        if cl_off + 24 + nuv * 4 <= cl_len {
                            for ui in 0..nuv {
                                let sv = unsafe {
                                    *(cage.add(cl_off + 24 + ui * 4) as *const ibex_value::SmallValue)
                                };
                                let inner_sv = if sv.tag() == ibex_value::STAG_CELL {
                                    if let Some(cp) = sv.as_ptr() {
                                        let co = cp.raw() as usize;
                                        if co != 0 && co + 16 <= cl_len {
                                            unsafe { *(cage.add(co + crate::abi::UPVAL_OFF_VALUE) as *const ibex_value::SmallValue) }
                                        } else {
                                            sv
                                        }
                                    } else {
                                        sv
                                    }
                                } else {
                                    sv
                                };
                                if inner_sv.tag() == ibex_value::STAG_OBJECT
                                    && let Some(tp) = inner_sv.as_ptr()
                                {
                                    let to = tp.raw() as usize;
                                    if to != 0 && to + 24 <= cl_len {
                                        let th = unsafe { *(cage.add(to) as *const ibex_heap::CellHeader) };
                                        let tmod = unsafe { *(cage.add(to + 20) as *const u32) };
                                        if th.kind() == Some(ibex_heap::CellKind::Closure)
                                            && tmod == mod_id
                                        {
                                            snap.upval_closures.insert(ui as u8, th.extra);
                                        } else if th.kind() == Some(ibex_heap::CellKind::NativeFn) {
                                            snap.upval_natives.insert(ui as u8, th.extra);
                                        } else if let Some(k) = classify_ta_off(to) {
                                            snap.upval_ta_kinds.insert(ui as u8, k);
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
        // Also capture live monomorphic IC hints for small candidate inlining callees
        // (`upval_closures`, `param_closures`, and `ProtoJsMethod` targets)!
        let mut candidate_callees: Vec<u32> = Vec::new();
        for &cfid in snap.upval_closures.values() {
            if cfid != fn_id && !candidate_callees.contains(&cfid) {
                candidate_callees.push(cfid);
            }
        }
        for &cfid in snap.param_closures.values() {
            if cfid != fn_id && !candidate_callees.contains(&cfid) {
                candidate_callees.push(cfid);
            }
        }
        for hint in snap.ic_hints.values() {
            if let &IcHint::ProtoJsMethod { fn_id: cfid, .. } = hint
                && cfid != fn_id
                && !candidate_callees.contains(&cfid)
            {
                candidate_callees.push(cfid);
            }
        }
        if let Some(m) = vm.modules.get(mod_id as usize) {
            for cfid in candidate_callees {
                if let Some(cpics) = m.ics_storage.get(cfid as usize)
                    && cpics.len() <= 16
                {
                    for (cslot, cpic) in cpics.iter().enumerate() {
                        if let Some(chint) = classify_live_pic(vm, cpic, cur_epoch, snap.proto_mutation_epoch) {
                            snap.callee_ic_hints.insert((cfid, cslot as u8), chint);
                        }
                    }
                }
            }
        }
        snap
    }
}

fn classify_live_pic(
    vm: &Vm,
    pic: &Pic4,
    cur_gc_epoch: u32,
    proto_mut_epoch: u32,
) -> Option<IcHint> {
    let e0 = pic.entries[0];
    if e0.shape_id == 0 {
        return None;
    }
    // Only specialize monomorphic sites here (entries[1] empty).
    if pic.entries[1].shape_id != 0 {
        return None;
    }
    let kind = e0.kind_epoch & 0xff;
    let epoch = e0.kind_epoch >> 8;
    if (kind == PIC_OWN_INLINE || kind == PIC_OWN_OVERFLOW) && e0.shape_id < 0x8000_0000 {
        let is_overflow = kind == PIC_OWN_OVERFLOW;
        // Reject dict shapes (`LLP 0029` §3.4).
        if vm.shapes.is_valid_id(e0.shape_id) && !vm.shapes.is_dict(e0.shape_id) && e0.slot < 512 {
            // Detect immutable Math builtin own properties (inline OR overflow: `Math` has 25+ properties!).
            let math_ptr = vm.roots.intrinsics.math_obj;
            if !math_ptr.is_null() {
                let cage = vm.heap.cage_base();
                let m_hdr = unsafe { *(cage.add(math_ptr.raw() as usize) as *const ibex_heap::CellHeader) };
                if m_hdr.kind() == Some(ibex_heap::CellKind::Object) && m_hdr.extra == e0.shape_id {
                    let sv_opt = if !is_overflow && e0.slot < m_hdr.aux() as u32 {
                        Some(unsafe {
                            *(cage.add(math_ptr.raw() as usize + 16 + (e0.slot as usize) * 4)
                                as *const ibex_value::SmallValue)
                        })
                    } else if is_overflow {
                        let ov_off = unsafe {
                            *(cage.add(math_ptr.raw() as usize + 8) as *const u32)
                        };
                        if ov_off != 0 {
                            let ov_len = unsafe { *(cage.add(ov_off as usize + 8) as *const u32) };
                            if e0.slot < ov_len {
                                Some(unsafe {
                                    *(cage.add(ov_off as usize + 16 + (e0.slot as usize) * 4)
                                        as *const ibex_value::SmallValue)
                                })
                            } else {
                                None
                            }
                        } else {
                            None
                        }
                    } else {
                        None
                    };
                    if let Some(sv) = sv_opt
                        && let Some(nf_ptr) = sv.as_ptr()
                        && sv.tag() == ibex_value::STAG_OBJECT
                    {
                        let n_hdr = unsafe {
                            *(cage.add(nf_ptr.raw() as usize) as *const ibex_heap::CellHeader)
                        };
                        if n_hdr.kind() == Some(ibex_heap::CellKind::NativeFn) {
                            return Some(IcHint::OwnNativeFn {
                                shape_id: e0.shape_id,
                                slot: e0.slot as u16,
                                is_overflow,
                                builtin_id: n_hdr.extra,
                            });
                        }
                    }
                }
            }
            if is_overflow {
                return Some(IcHint::MonoOwnOverflow {
                    shape_id: e0.shape_id,
                    ov_slot: e0.slot as u16,
                });
            }
            return Some(IcHint::MonoOwnInline {
                shape_id: e0.shape_id,
                slot: e0.slot as u16,
            });
        }
    } else if (kind == PIC_PROTO_INLINE || kind == PIC_PROTO_OVERFLOW) && epoch == cur_gc_epoch {
        if e0.shape_id == SYNTH_SHAPE_STRING {
            // Verify the cached holder slot is actually the unmodified NativeFn (e.g. charCodeAt == 73)!
            let holder_off = e0.aux_u32;
            let mut bid = 0u32;
            if holder_off != 0 && (holder_off as usize) + 16 < vm.heap.cage_len() {
                let cage = vm.heap.cage_base();
                let h_hdr = unsafe { *(cage.add(holder_off as usize) as *const ibex_heap::CellHeader) };
                if h_hdr.kind() == Some(ibex_heap::CellKind::Object) {
                    let sv_opt = if kind == PIC_PROTO_INLINE && e0.slot < h_hdr.aux() as u32 {
                        Some(unsafe {
                            *(cage.add(holder_off as usize + 16 + (e0.slot as usize) * 4)
                                as *const ibex_value::SmallValue)
                        })
                    } else if kind == PIC_PROTO_OVERFLOW {
                        let ov_off = unsafe { *(cage.add(holder_off as usize + 8) as *const u32) };
                        if ov_off != 0 {
                            let ov_len = unsafe { *(cage.add(ov_off as usize + 8) as *const u32) };
                            if e0.slot < ov_len {
                                Some(unsafe {
                                    *(cage.add(ov_off as usize + 16 + (e0.slot as usize) * 4)
                                        as *const ibex_value::SmallValue)
                                })
                            } else {
                                None
                            }
                        } else {
                            None
                        }
                    } else {
                        None
                    };
                    if let Some(sv) = sv_opt
                        && let Some(nf_ptr) = sv.as_ptr()
                        && sv.tag() == ibex_value::STAG_OBJECT
                    {
                        let n_hdr = unsafe {
                            *(cage.add(nf_ptr.raw() as usize) as *const ibex_heap::CellHeader)
                        };
                        if n_hdr.kind() == Some(ibex_heap::CellKind::NativeFn) {
                            bid = n_hdr.extra;
                        }
                    }
                }
            }
            if bid != 0 {
                return Some(IcHint::StringMethod {
                    proto_mutation_epoch: proto_mut_epoch,
                });
            }
        }
        // Check if holder[slot] is an unmodified NativeFn (e.g. Math.imul) OR a same-module JS Closure (`C.prototype.m`)!
        let holder_off = e0.aux_u32;
        if holder_off != 0 && (holder_off as usize) + 16 < vm.heap.cage_len() {
            let cage = vm.heap.cage_base();
            let h_hdr = unsafe { *(cage.add(holder_off as usize) as *const ibex_heap::CellHeader) };
            if h_hdr.kind() == Some(ibex_heap::CellKind::Object) {
                let sv_opt = if kind == PIC_PROTO_INLINE && e0.slot < h_hdr.aux() as u32 {
                    Some(unsafe {
                        *(cage.add(holder_off as usize + 16 + (e0.slot as usize) * 4)
                            as *const ibex_value::SmallValue)
                    })
                } else if kind == PIC_PROTO_OVERFLOW {
                    let ov_off = unsafe { *(cage.add(holder_off as usize + 8) as *const u32) };
                    if ov_off != 0 {
                        let ov_len = unsafe { *(cage.add(ov_off as usize + 8) as *const u32) };
                        if e0.slot < ov_len {
                            Some(unsafe {
                                *(cage.add(ov_off as usize + 16 + (e0.slot as usize) * 4)
                                    as *const ibex_value::SmallValue)
                            })
                        } else {
                            None
                        }
                    } else {
                        None
                    }
                } else {
                    None
                };
                if let Some(sv) = sv_opt
                    && let Some(nf_ptr) = sv.as_ptr()
                    && sv.tag() == ibex_value::STAG_OBJECT
                {
                    let n_hdr = unsafe {
                        *(cage.add(nf_ptr.raw() as usize) as *const ibex_heap::CellHeader)
                    };
                    if n_hdr.kind() == Some(ibex_heap::CellKind::NativeFn) {
                        return Some(IcHint::ProtoMethod {
                            proto_mutation_epoch: proto_mut_epoch,
                            builtin_id: n_hdr.extra,
                        });
                    }
                    if n_hdr.kind() == Some(ibex_heap::CellKind::Closure)
                        && e0.shape_id != 0
                        && e0.shape_id < 0x4000_0000
                        && vm.shapes.is_valid_id(e0.shape_id)
                        && !vm.shapes.is_dict(e0.shape_id)
                    {
                        let cl_mod = unsafe {
                            (*(cage.add(nf_ptr.raw() as usize) as *const ibex_heap::ClosureCell))
                                .module_id
                        };
                        if cl_mod == vm.state.cur_module_id {
                            return Some(IcHint::ProtoJsMethod {
                                recv_shape_id: e0.shape_id,
                                proto_mutation_epoch: proto_mut_epoch,
                                fn_id: n_hdr.extra,
                            });
                        }
                    }
                }
            }
        }
    }
    None
}
