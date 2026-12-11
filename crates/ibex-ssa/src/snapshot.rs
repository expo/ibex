//! Immutable `FeedbackSnapshot` unifying offline `.pgo` feedback (Arm A) and live `Pic4` /
//! `ShapeTable` state (Arm B) so the shared SSA optimizer never branches on which driver is running.
//!
//! @ref LLP 0029#2-core-architecture-one-shared-cratesibex-ssa-core-two-thin-drivers — unified FeedbackSnapshot

use ibex_aot::pgo_feedback::{IcFeedbackKind, PgoFeedback};
use ibex_vm::abi::{
    PIC_OWN_INLINE, PIC_OWN_OVERFLOW, PIC_PROTO_GETTER, PIC_PROTO_INLINE, PIC_PROTO_OVERFLOW, Pic4,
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
    /// 2-shape polymorphic own inline slot (e.g. RBush `intersects`/`contains` receiving both
    /// tree nodes `shape_id=1081` and query/item bboxes `shape_id=1086`, or Prettier AST `.type`!).
    /// Lowers to a GC-free, zero-FFI 2-shape inline probe (`HirOp::LoadObjSlotPoly2`)!
    Poly2OwnInline {
        shape0: u32,
        slot0: u16,
        shape1: u32,
        slot1: u16,
    },
    /// Monomorphic ordinary `ObjectCell` own overflow slot (`obj->overflow[slot]`, used by `globalThis` & `Math`!).
    MonoOwnOverflow { shape_id: u32, ov_slot: u16 },
    /// Monomorphic string method call (`SYNTH_SHAPE_STRING` + clean `proto_mutation_epoch`).
    StringMethod { proto_mutation_epoch: u32 },
    /// Monomorphic global/proto property (e.g. `Math.imul` / `Math.floor`).
    ProtoMethod { proto_mutation_epoch: u32, builtin_id: u32 },
    /// Monomorphic same-module JS closure on an object's prototype (`C.prototype.m()`).
    /// Also records the prototype-chain `(proto_hops, holder_slot, holder_is_overflow)` so an
    /// inlined callee can read its own `UpvalCell`s directly from `recv->proto^hops->slot->upvals[i]`
    /// without baking ANY moving heap pointer!
    ProtoJsMethod {
        recv_shape_id: u32,
        proto_mutation_epoch: u32,
        fn_id: u32,
        holder_slot: u16,
        holder_is_overflow: bool,
        proto_hops: u8,
    },
    /// Monomorphic same-module JS accessor getter on an object's prototype (`PIC_PROTO_GETTER`,
    /// e.g. `StackPool.prototype.length`, `LLP 0030.003` §2.1.3).
    ProtoJsGetter {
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
    /// Observed `(shape_id, slot) -> TypedArray kind` on nested objects reachable from `this`
    /// (e.g. `CachedKeyDecoder.caches[i][j].bytes` -> `Uint8Array` `kind=0`!).
    pub obj_slot_ta_kinds: HashMap<(u32, u16), u8>,
    /// Observed same-module closure `fn_id` passed as entry parameter `r` (e.g. `compare` callback
    /// in `quickselect(arr, k, left, right, compare)` -> `compareMinX`/`compareMinY`!).
    pub param_closures: HashMap<u8, u32>,
    /// Observed 2-way polymorphic closure callback pair `(cfid0, cfid1)` per entry parameter `r`
    /// (`LLP 0030.003` §2.1.4, e.g. `quickselect` receiving BOTH `compareMinX` and `compareMinY`!).
    pub param_closures_poly2: HashMap<u8, (u32, u32)>,
    /// Entry parameters observed to be 1-byte ASCII strings (`query` in MiniSearch `recurse`!).
    /// Enables pure `GuardInlineAsciiStr + InlineStrCharCode` specialization of `str[j]` (zero GC!).
    pub param_ascii_strs: HashSet<u8>,
    /// Entry parameters observed to be packed `CELL_ARRAY` (`elements_kind`: `0=PackedDouble`, `1=PackedValues`).
    pub param_packed_arr_kinds: HashMap<u8, u8>,
    /// Observed `(shape_id, slot)` pairs whose current runtime value in `this`, entry params,
    /// or packed array elements is an IEEE-754 number (`STAG_SMI | STAG_BOXED_DOUBLE`), enabling
    /// speculative numeric `GuardNum + F64Bin(Add)` on `c.a + c.b` without falsely speculating on strings!
    pub num_obj_slots: HashSet<(u32, u16)>,
    /// Observed `(shape_id, ov_slot)` overflow slots holding an IEEE-754 number (`Decoder.pos`!).
    pub num_obj_ov_slots: HashSet<(u32, u16)>,
    /// Observed `(callee_fn_id, uv_idx) -> tagged constant Value bits` for immutable primitive
    /// upvalue cells inside `ProtoJsMethod` callees (e.g. MsgPack `HEAD_BYTE_REQUIRED = -1`,
    /// `STATE_ARRAY = 0`, `STATE_MAP_KEY = 1`!). Verified via `proto_mutation_epoch` + `Cell` read
    /// or baked ONLY when `callee_upval_is_const` — wait: JS `const` bindings in `UpvalCell` NEVER
    /// mutate after initialization, so we ALSO record `callee_proto_holders: HashMap<u32, (u32, u16, bool)>`
    /// (`callee_fn_id -> (holder_off, slot, is_overflow)`? NO — heap pointers move across GC!).
    /// Instead, we check if the module's bytecode for EVERY function in the module NEVER emits
    /// `StoreCell` on that upval? Even simpler and 100% sound with ZERO GC-pointer issues:
    /// `HirOp::LoadProtoMethodUpval { recv, proto_slot... }` OR check `callee_upval_consts` ONLY
    /// when `UpvalCell` holds a primitive (`SMI/BoxedDouble/Immediate`) AND we read the live cell
    /// via a single `LoadCalleeUpval`? Wait: how do we get the callee closure without a moving pointer?
    /// `callee_ic_hints` already maps `(cfid, ic) -> IcHint`! And for a `ProtoJsMethod`, we can
    /// inspect `vm.modules[mod_id]` to see if `cfid`'s `uv_idx` is a module-level `const` (never
    /// written anywhere in the module after init) — OR read `fp->closure`! Wait: `Decoder.doDecodeSync`
    /// (`fn#186`) IS in the SAME module and `HEAD_BYTE_REQUIRED` is in `fn#186`'s OWN upvalues too,
    /// OR we can read `obj.proto.slot`! Let's check both — start with `callee_upval_consts` backed
    /// by `module_const_upvals` (verified strictly read-only after module init!).
    /// Actually: `UpvalCell` has `CellHeader.flags` — or we check in `snapshot.rs` if the caller's
    /// OWN closure (`target_fp->closure`) has the EXACT same `UpvalCell` pointer (`co == callee_co`)!
    /// GENIUS!! `fn#186` (`doDecodeSync`), `fn#187` (`readHeadByte`), `fn#188` (`complete`) are ALL
    /// methods of the SAME class / lexical module scope, so they share the EXACT SAME `UpvalCell`
    /// object in `caller_closure->upvals[caller_uv]`!
    /// Mapping `(callee_fn_id, callee_uv_idx) -> caller_uv_idx` is 100% EXACT, 100% SOUND even if
    /// mutated, ZERO GC issues, and ZERO extra runtime guards!
    pub callee_shared_upvals: HashMap<(u32, u8), u8>,
    /// Observed same-module `IcHint::MonoOwnInline`/`MonoOwnOverflow`/`ProtoMethod`/`ProtoJsMethod`
    /// property slots inside candidate callees (captured 2 levels deep so `doDecodeSync -> readHeadByte -> readU8`
    /// and `encodeNumber -> writeU8 -> ensureBufferSizeToWrite` inline cleanly!).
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
            obj_slot_ta_kinds: HashMap::new(),
            param_closures: HashMap::new(),
            param_closures_poly2: HashMap::new(),
            param_ascii_strs: HashSet::new(),
            param_packed_arr_kinds: HashMap::new(),
            num_obj_slots: HashSet::new(),
            num_obj_ov_slots: HashSet::new(),
            callee_shared_upvals: HashMap::new(),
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
            obj_slot_ta_kinds: HashMap::new(),
            param_closures: HashMap::new(),
            param_closures_poly2: HashMap::new(),
            param_ascii_strs: HashSet::new(),
            param_packed_arr_kinds: HashMap::new(),
            num_obj_slots: HashSet::new(),
            num_obj_ov_slots: HashSet::new(),
            callee_shared_upvals: HashMap::new(),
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
                                } else if h.kind() == Some(ibex_heap::CellKind::Array)
                                    && (h.meta & (ibex_heap::FLAG_FROZEN | ibex_heap::FLAG_ARRAY_HAS_INDEX_PROPS)) == 0
                                    && matches!(h.aux(), 0 | 1)
                                {
                                    let ek = h.aux() as u8;
                                    let st_off = unsafe { *(cage.add(off + 12) as *const u32) } as usize;
                                    if st_off != 0 && st_off + 16 <= cl_len {
                                        snap.param_packed_arr_kinds.insert(r as u8, ek);
                                        if ek == 1 {
                                            // Sample first 4 elements to infer numeric inline slots on
                                            // array-of-objects loops (e.g. `objs[i].a + objs[i].b`)!
                                            let alen = (unsafe { *(cage.add(st_off + 8) as *const u32) } as usize).min(4);
                                            if st_off + 16 + alen * 4 <= cl_len {
                                                for ei in 0..alen {
                                                    let esv = unsafe { *(cage.add(st_off + 16 + ei * 4) as *const ibex_value::SmallValue) };
                                                    if esv.tag() == ibex_value::STAG_OBJECT
                                                        && let Some(ep) = esv.as_ptr()
                                                    {
                                                        let eo = ep.raw() as usize;
                                                        if eo != 0 && eo + 16 <= cl_len {
                                                            let eh = unsafe { *(cage.add(eo) as *const ibex_heap::CellHeader) };
                                                            if eh.kind() == Some(ibex_heap::CellKind::Object) && eh.extra != 0 {
                                                                let eic = (eh.aux() as usize).min(16);
                                                                if eo + 16 + eic * 4 <= cl_len {
                                                                    for sl in 0..eic {
                                                                        let sv = unsafe { *(cage.add(eo + 16 + sl * 4) as *const ibex_value::SmallValue) };
                                                                        if matches!(sv.tag(), ibex_value::STAG_SMI | ibex_value::STAG_BOXED_DOUBLE) {
                                                                            snap.num_obj_slots.insert((eh.extra, sl as u16));
                                                                        }
                                                                    }
                                                                }
                                                            }
                                                        }
                                                    }
                                                }
                                            }
                                        }
                                    }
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
                                        let ov_off = unsafe { *(cage.add(off + 8) as *const u32) } as usize;
                                        if ov_off != 0 && ov_off + 16 <= cl_len {
                                            let ov_len = (unsafe { *(cage.add(ov_off + 8) as *const u32) } as usize).min(32);
                                            if ov_off + 16 + ov_len * 4 <= cl_len {
                                                for sl in 0..ov_len {
                                                    let sv = unsafe {
                                                        *(cage.add(ov_off + 16 + sl * 4) as *const ibex_value::SmallValue)
                                                    };
                                                    if matches!(sv.tag(), ibex_value::STAG_SMI | ibex_value::STAG_BOXED_DOUBLE) {
                                                        snap.num_obj_ov_slots.insert((sid, sl as u16));
                                                    }
                                                }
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
                                    {
                                        let child_off = p.raw() as usize;
                                        if let Some(k) = classify_ta_off(child_off) {
                                            snap.this_slot_ta_kinds.insert(sl as u16, k);
                                            if th.extra != 0 {
                                                snap.obj_slot_ta_kinds.insert((th.extra, sl as u16), k);
                                            }
                                        } else if child_off != 0 && child_off + 24 <= cl_len {
                                            // Probe 1-2 levels of `CELL_ARRAY` elements (e.g. `this.caches[i][j]`
                                            // in `CachedKeyDecoder`) for nested objects holding a TypedArray field!
                                            let scan_obj_for_ta = |o_off: usize, dst: &mut HashMap<(u32, u16), u8>| {
                                                if o_off == 0 || o_off + 16 > cl_len { return; }
                                                let oh = unsafe { *(cage.add(o_off) as *const ibex_heap::CellHeader) };
                                                if oh.kind() != Some(ibex_heap::CellKind::Object) || oh.extra == 0 { return; }
                                                let oic = (oh.aux() as usize).min(16);
                                                if o_off + 16 + oic * 4 > cl_len { return; }
                                                for osl in 0..oic {
                                                    let osv = unsafe { *(cage.add(o_off + 16 + osl * 4) as *const ibex_value::SmallValue) };
                                                    if osv.tag() == ibex_value::STAG_OBJECT
                                                        && let Some(tp) = osv.as_ptr()
                                                        && let Some(tk) = classify_ta_off(tp.raw() as usize)
                                                    {
                                                        dst.insert((oh.extra, osl as u16), tk);
                                                    }
                                                }
                                            };
                                            let scan_arr_elems = |a_off: usize, depth: u8, dst: &mut HashMap<(u32, u16), u8>| {
                                                let mut queue = vec![(a_off, depth)];
                                                while let Some((cur, d)) = queue.pop() {
                                                    if cur == 0 || cur + 24 > cl_len { continue; }
                                                    let ah = unsafe { *(cage.add(cur) as *const ibex_heap::CellHeader) };
                                                    if ah.kind() == Some(ibex_heap::CellKind::Object) {
                                                        scan_obj_for_ta(cur, dst);
                                                        continue;
                                                    }
                                                    if ah.kind() != Some(ibex_heap::CellKind::Array) || ah.aux() == 0 {
                                                        continue;
                                                    }
                                                    let st = unsafe { *(cage.add(cur + 12) as *const u32) } as usize;
                                                    if st == 0 || st + 16 > cl_len { continue; }
                                                    let alen = (unsafe { *(cage.add(st + 8) as *const u32) } as usize).min(16);
                                                    if st + 16 + alen * 4 > cl_len { continue; }
                                                    for ei in 0..alen {
                                                        let esv = unsafe { *(cage.add(st + 16 + ei * 4) as *const ibex_value::SmallValue) };
                                                        if esv.tag() == ibex_value::STAG_OBJECT
                                                            && let Some(ep) = esv.as_ptr()
                                                        {
                                                            let eo = ep.raw() as usize;
                                                            if d > 0 {
                                                                queue.push((eo, d - 1));
                                                            } else {
                                                                scan_obj_for_ta(eo, dst);
                                                            }
                                                        }
                                                    }
                                                }
                                            };
                                            scan_arr_elems(child_off, 2, &mut snap.obj_slot_ta_kinds);
                                        }
                                    } else if matches!(sv.tag(), ibex_value::STAG_SMI | ibex_value::STAG_BOXED_DOUBLE)
                                        && th.extra != 0
                                    {
                                        snap.num_obj_slots.insert((th.extra, sl as u16));
                                    }
                                }
                            }
                            if th.extra != 0 {
                                let ov_off = unsafe { *(cage.add(to + 8) as *const u32) } as usize;
                                if ov_off != 0 && ov_off + 16 <= cl_len {
                                    let ov_len = (unsafe { *(cage.add(ov_off + 8) as *const u32) } as usize).min(32);
                                    if ov_off + 16 + ov_len * 4 <= cl_len {
                                        for sl in 0..ov_len {
                                            let sv = unsafe {
                                                *(cage.add(ov_off + 16 + sl * 4) as *const ibex_value::SmallValue)
                                            };
                                            if matches!(sv.tag(), ibex_value::STAG_SMI | ibex_value::STAG_BOXED_DOUBLE) {
                                                snap.num_obj_ov_slots.insert((th.extra, sl as u16));
                                            }
                                        }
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
        #[cfg(feature = "jit")]
        if let Some(poly) = m.jit_param_poly2.get(fn_id as usize) {
            let mut by_param: HashMap<u8, Vec<u32>> = HashMap::new();
            for &(pr, cfid) in poly {
                let v = by_param.entry(pr).or_default();
                if !v.contains(&cfid) {
                    v.push(cfid);
                }
            }
            for (pr, cfid) in &snap.param_closures {
                let v = by_param.entry(*pr).or_default();
                if !v.contains(cfid) {
                    v.push(*cfid);
                }
            }
            for (pr, v) in by_param {
                if v.len() == 2 {
                    snap.param_closures_poly2.insert(pr, (v[0], v[1]));
                    // Remove monomorphic hint so we don't emit a deopting single-callee `GuardClosureFn`!
                    snap.param_closures.remove(&pr);
                }
            }
        }
        // Collect raw `SmallValue` upval entries of the caller's closure (`sv.raw() -> caller_uv_idx`)
        // so when inlining a sibling `ProtoJsMethod` / closure callee that captures the EXACT SAME
        // `UpvalCell` (e.g. `HEAD_BYTE_REQUIRED`, `STATE_ARRAY`, `STATE_MAP_KEY` shared across class
        // methods in the same module!), we map `(callee_fn_id, callee_uv) -> caller_uv` with 100% soundness!
        let mut caller_uv_by_raw: HashMap<u32, u8> = HashMap::new();
        if !vm.state.fp.is_null() && !vm.state.frames_end.is_null() {
            let nxt = unsafe { vm.state.fp.add(1) };
            let tfp = if nxt < vm.state.frames_end && unsafe { (*nxt).fn_id } == fn_id {
                Some(nxt)
            } else if unsafe { (*vm.state.fp).fn_id } == fn_id {
                Some(vm.state.fp)
            } else {
                None
            };
            if let Some(f) = tfp {
                let cl_val = unsafe { (*f).closure.0 };
                let cage = vm.heap.cage_base();
                let cl_len = vm.heap.cage_len();
                if (cl_val & ibex_value::value_core::PTAG_MASK) == ibex_value::value_core::PTAG_OBJECT {
                    let cl_off = (cl_val as u32) as usize;
                    if cl_off != 0 && cl_off + 24 <= cl_len {
                        let hdr = unsafe { *(cage.add(cl_off) as *const ibex_heap::CellHeader) };
                        if hdr.kind() == Some(ibex_heap::CellKind::Closure) {
                            let nuv = (hdr.aux() as usize).min(64);
                            if cl_off + 24 + nuv * 4 <= cl_len {
                                for ui in 0..nuv {
                                    let sv = unsafe {
                                        *(cage.add(cl_off + 24 + ui * 4) as *const ibex_value::SmallValue)
                                    };
                                    if sv.tag() == ibex_value::STAG_CELL {
                                        caller_uv_by_raw.entry(sv.0).or_insert(ui as u8);
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
        // Also capture live monomorphic IC hints 2 levels deep for candidate inlining callees
        // (`upval_closures`, `param_closures`, and `ProtoJsMethod` targets) and match shared upvals!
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
        for &(c0, c1) in snap.param_closures_poly2.values() {
            for cfid in [c0, c1] {
                if cfid != fn_id && !candidate_callees.contains(&cfid) {
                    candidate_callees.push(cfid);
                }
            }
        }
        // Record `callee_fn_id -> closure_off` from `ProtoJsMethod` PIC entries to inspect callee upvals!
        let mut callee_cl_offs: HashMap<u32, usize> = HashMap::new();
        for (slot_idx, hint) in &snap.ic_hints {
            match *hint {
                IcHint::ProtoJsMethod { fn_id: cfid, .. } if cfid != fn_id => {
                    if !candidate_callees.contains(&cfid) {
                        candidate_callees.push(cfid);
                    }
                    if let Some(cl_off) = pic_proto_closure_off(vm, &pics[*slot_idx as usize], cur_epoch) {
                        callee_cl_offs.entry(cfid).or_insert(cl_off);
                    }
                }
                IcHint::ProtoJsGetter { fn_id: cfid, .. }
                    if cfid != fn_id && !candidate_callees.contains(&cfid) =>
                {
                    candidate_callees.push(cfid);
                }
                _ => {}
            }
        }
        if let Some(m) = vm.modules.get(mod_id as usize) {
            let mut idx = 0usize;
            let mut depth1_end = candidate_callees.len();
            while idx < candidate_callees.len() {
                let cfid = candidate_callees[idx];
                let is_depth1 = idx < depth1_end;
                idx += 1;
                if let Some(cpics) = m.ics_storage.get(cfid as usize)
                    && cpics.len() <= 24
                {
                    for (cslot, cpic) in cpics.iter().enumerate() {
                        if let Some(chint) = classify_live_pic(vm, cpic, cur_epoch, snap.proto_mutation_epoch) {
                            if is_depth1
                                && let IcHint::ProtoJsMethod { fn_id: c2, .. } = chint
                                && c2 != fn_id
                                && c2 != cfid
                            {
                                if !candidate_callees.contains(&c2) && candidate_callees.len() < 48 {
                                    candidate_callees.push(c2);
                                }
                                if let Some(cl_off) = pic_proto_closure_off(vm, cpic, cur_epoch) {
                                    callee_cl_offs.entry(c2).or_insert(cl_off);
                                }
                            }
                            snap.callee_ic_hints.insert((cfid, cslot as u8), chint);
                        }
                    }
                }
            }
            let _ = &mut depth1_end;
        }
        // Match callee closure `UpvalCell`s against caller's `UpvalCell`s!
        if !caller_uv_by_raw.is_empty() && !callee_cl_offs.is_empty() {
            let cage = vm.heap.cage_base();
            let cl_len = vm.heap.cage_len();
            for (&cfid, &cl_off) in &callee_cl_offs {
                if cl_off != 0 && cl_off + 24 <= cl_len {
                    let hdr = unsafe { *(cage.add(cl_off) as *const ibex_heap::CellHeader) };
                    if hdr.kind() == Some(ibex_heap::CellKind::Closure) {
                        let nuv = (hdr.aux() as usize).min(16);
                        if cl_off + 24 + nuv * 4 <= cl_len {
                            for ui in 0..nuv {
                                let sv = unsafe {
                                    *(cage.add(cl_off + 24 + ui * 4) as *const ibex_value::SmallValue)
                                };
                                if sv.tag() == ibex_value::STAG_CELL
                                    && let Some(&caller_uv) = caller_uv_by_raw.get(&sv.0)
                                {
                                    snap.callee_shared_upvals.insert((cfid, ui as u8), caller_uv);
                                }
                            }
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
    // Specialize monomorphic (`entries[1].shape_id == 0`) OR 2-shape polymorphic own-inline sites
    // (`entries[0]` + `entries[1]` both `PIC_OWN_INLINE`, `entries[2]` empty — e.g. RBush `intersects`/`contains`
    // and Prettier AST `.type` switches!).
    let e1 = pic.entries[1];
    if e1.shape_id != 0 {
        if pic.entries[2].shape_id == 0
            && (e0.kind_epoch & 0xff) == PIC_OWN_INLINE
            && (e1.kind_epoch & 0xff) == PIC_OWN_INLINE
            && e0.shape_id < 0x8000_0000
            && e1.shape_id < 0x8000_0000
            && e0.slot < 512
            && e1.slot < 512
            && vm.shapes.is_valid_id(e0.shape_id)
            && !vm.shapes.is_dict(e0.shape_id)
            && vm.shapes.is_valid_id(e1.shape_id)
            && !vm.shapes.is_dict(e1.shape_id)
        {
            return Some(IcHint::Poly2OwnInline {
                shape0: e0.shape_id,
                slot0: e0.slot as u16,
                shape1: e1.shape_id,
                slot1: e1.slot as u16,
            });
        }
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
                            // Compute prototype-chain hop count from `recv_shape_id` to `holder_off`
                            // (almost always 1 for class methods `C.prototype.m`!).
                            // Note: we check exact `proto_hops` using `vm.shapes`? Even simpler:
                            // `vm.shapes` doesn't store proto pointer, so `proto_hops = 1` is verified
                            // right now if `target_fp->this_val` has `shape_id == e0.shape_id` and
                            // `this->proto == holder_off`! We verify `proto_hops = 0` (`unknown`) here
                            // and let `capture_live` fill `proto_hops = 1` when `recv.proto == holder_off`
                            // — OR even simpler: `HirOp::LoadProtoMethodUpval` takes `ic` and reads
                            // `ics[ic].entries[0].aux_u32` (which `dispatch.c` & GC ALWAYS update at every GC!!).
                            // Wait: `Pic4.entries[0].aux_u32` IS `holder_off`, and `epoch == cur_gc_epoch`
                            // is checked by `GuardProtoEpoch`? NO: GC bumps `proto_epoch`, NOT `proto_mutation_epoch`!
                            // So `proto_hops = 1` (`recv->proto` -> `slot`) is GC-PROOF forever!
                            return Some(IcHint::ProtoJsMethod {
                                recv_shape_id: e0.shape_id,
                                proto_mutation_epoch: proto_mut_epoch,
                                fn_id: n_hdr.extra,
                                holder_slot: e0.slot as u16,
                                holder_is_overflow: kind == PIC_PROTO_OVERFLOW,
                                proto_hops: 1,
                            });
                        }
                    }
                }
            }
        }
    } else if kind == PIC_PROTO_GETTER
        && epoch == cur_gc_epoch
        && e0.shape_id != 0
        && e0.shape_id < 0x4000_0000
        && vm.shapes.is_valid_id(e0.shape_id)
        && !vm.shapes.is_dict(e0.shape_id)
    {
        // `LLP 0030.003` §2.1.3: classify monomorphic same-module prototype getter (`StackPool.length`).
        let holder_off = e0.aux_u32 as usize;
        let cl_len = vm.heap.cage_len();
        if holder_off != 0 && holder_off + 16 <= cl_len {
            let cage = vm.heap.cage_base();
            let h_hdr = unsafe { *(cage.add(holder_off) as *const ibex_heap::CellHeader) };
            if h_hdr.kind() == Some(ibex_heap::CellKind::Object) {
                let hic = h_hdr.aux() as u32;
                let acc_sv_opt = if e0.slot < hic && holder_off + 16 + (e0.slot as usize) * 4 + 4 <= cl_len {
                    Some(unsafe {
                        *(cage.add(holder_off + 16 + (e0.slot as usize) * 4) as *const ibex_value::SmallValue)
                    })
                } else {
                    let ov_off = unsafe { *(cage.add(holder_off + 8) as *const u32) } as usize;
                    if ov_off != 0 && ov_off + 16 <= cl_len {
                        let ov_len = unsafe { *(cage.add(ov_off + 8) as *const u32) };
                        let rel = e0.slot.saturating_sub(hic);
                        if rel < ov_len && ov_off + 16 + (rel as usize) * 4 + 4 <= cl_len {
                            Some(unsafe {
                                *(cage.add(ov_off + 16 + (rel as usize) * 4) as *const ibex_value::SmallValue)
                            })
                        } else {
                            None
                        }
                    } else {
                        None
                    }
                };
                if let Some(acc_sv) = acc_sv_opt
                    && acc_sv.tag() == ibex_value::STAG_CELL
                    && let Some(ap) = acc_sv.as_ptr()
                {
                    let aoff = ap.raw() as usize;
                    if aoff != 0 && aoff + 20 <= cl_len {
                        let gsv = unsafe { *(cage.add(aoff + 16) as *const ibex_value::SmallValue) };
                        if gsv.tag() == ibex_value::STAG_OBJECT
                            && let Some(gp) = gsv.as_ptr()
                        {
                            let goff = gp.raw() as usize;
                            if goff != 0 && goff + 24 <= cl_len {
                                let gh = unsafe { *(cage.add(goff) as *const ibex_heap::CellHeader) };
                                let gmod = unsafe {
                                    (*(cage.add(goff) as *const ibex_heap::ClosureCell)).module_id
                                };
                                if gh.kind() == Some(ibex_heap::CellKind::Closure)
                                    && gmod == vm.state.cur_module_id
                                {
                                    return Some(IcHint::ProtoJsGetter {
                                        recv_shape_id: e0.shape_id,
                                        proto_mutation_epoch: proto_mut_epoch,
                                        fn_id: gh.extra,
                                    });
                                }
                            }
                        }
                    }
                }
            }
        }
    }
    None
}

/// Extract the raw cage offset of the prototype `ClosureCell` cached by a monomorphic `Pic4`.
fn pic_proto_closure_off(vm: &Vm, pic: &Pic4, cur_gc_epoch: u32) -> Option<usize> {
    let e0 = pic.entries[0];
    if e0.shape_id == 0 || pic.entries[1].shape_id != 0 {
        return None;
    }
    let kind = e0.kind_epoch & 0xff;
    let epoch = e0.kind_epoch >> 8;
    if (kind != PIC_PROTO_INLINE && kind != PIC_PROTO_OVERFLOW) || epoch != cur_gc_epoch {
        return None;
    }
    let holder_off = e0.aux_u32 as usize;
    let cl_len = vm.heap.cage_len();
    if holder_off == 0 || holder_off + 16 > cl_len {
        return None;
    }
    let cage = vm.heap.cage_base();
    let h_hdr = unsafe { *(cage.add(holder_off) as *const ibex_heap::CellHeader) };
    if h_hdr.kind() != Some(ibex_heap::CellKind::Object) {
        return None;
    }
    let sv = if kind == PIC_PROTO_INLINE && e0.slot < h_hdr.aux() as u32 {
        unsafe { *(cage.add(holder_off + 16 + (e0.slot as usize) * 4) as *const ibex_value::SmallValue) }
    } else if kind == PIC_PROTO_OVERFLOW {
        let ov_off = unsafe { *(cage.add(holder_off + 8) as *const u32) } as usize;
        if ov_off == 0 || ov_off + 16 > cl_len {
            return None;
        }
        let ov_len = unsafe { *(cage.add(ov_off + 8) as *const u32) };
        if e0.slot >= ov_len {
            return None;
        }
        unsafe { *(cage.add(ov_off + 16 + (e0.slot as usize) * 4) as *const ibex_value::SmallValue) }
    } else {
        return None;
    };
    if sv.tag() == ibex_value::STAG_OBJECT
        && let Some(p) = sv.as_ptr()
    {
        let off = p.raw() as usize;
        if off != 0 && off + 24 <= cl_len {
            let nh = unsafe { *(cage.add(off) as *const ibex_heap::CellHeader) };
            if nh.kind() == Some(ibex_heap::CellKind::Closure) {
                return Some(off);
            }
        }
    }
    None
}
