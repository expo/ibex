// VM error, configuration, and callback type definitions (included from `vm.rs`).

pub const MAX_SUPPORTED_FRAMES: usize = 65_536;
pub(crate) const MAX_NATIVE_REENTRIES: u32 = 2_047;

impl VmConfig {
    // @ref LLP 0005.001#settled-design-post-panel — scale VM storage independently of native depth.
    fn stack_capacity(&self) -> Result<(usize, usize), VmError> {
        if self.max_frames > MAX_SUPPORTED_FRAMES {
            return Err(VmError::Internal(format!(
                "VmConfig::max_frames {} exceeds the supported maximum {MAX_SUPPORTED_FRAMES}",
                self.max_frames
            )));
        }
        let frames = self.max_frames.max(8);
        let registers = frames.max(DEFAULT_MAX_FRAMES) * (DEFAULT_REG_STACK_LEN / DEFAULT_MAX_FRAMES);
        Ok((frames, registers))
    }
}

#[derive(Debug, Clone)]
pub enum VmError {
    Verify(String),
    Thrown(String),
    OutOfMemory,
    BudgetExceeded,
    Internal(String),
}

impl core::fmt::Display for VmError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::Verify(s) => write!(f, "verify error: {s}"),
            Self::Thrown(s) => write!(f, "uncaught exception: {s}"),
            Self::OutOfMemory => write!(f, "out of memory"),
            Self::BudgetExceeded => write!(f, "execution budget exceeded"),
            Self::Internal(s) => write!(f, "internal error: {s}"),
        }
    }
}

impl std::error::Error for VmError {}

pub type HostCapFn = Box<dyn FnMut(&mut Vm, HostCap, &[Value]) -> Result<Value, Value>>;
pub type PrintSinkFn = Box<dyn FnMut(&str)>;
/// Inputs to CreateDynamicFunction, coerced in argument order by the VM.
pub struct FunctionSource<'a> {
    pub params: &'a str,
    pub body: &'a str,
    pub is_async: bool,
    pub generator: bool,
}

pub type FunctionCompilerFn = fn(&Vm, FunctionSource<'_>) -> Result<Vec<u8>, String>;
/// @ref LLP 0019.003#6-source-loader — a script can evaluate another script.
/// Copy the hook before calling it so nested evaluation retains the compiler.
pub type EvalCompilerFn = fn(&mut Vm, &str) -> Result<Value, Value>;

/// Outcome of a stepped/resumable execution (`run_module_stepped` / `resume_with_fuel`).
#[derive(Copy, Clone, Debug)]
pub enum RunOutcome {
    Completed(Value),
    OutOfFuel,
}

pub struct VmConfig {
    pub max_heap_bytes: usize,
    /// Ask Linux to use large pages for the nursery and first 2 MiB of old
    /// space. Each partial page can occupy 2 MiB on the first write. Later
    /// promotions can prefault up to 128 KiB ahead of the allocation cursor.
    #[cfg(all(feature = "jit", target_os = "linux", target_arch = "x86_64"))]
    pub prefer_huge_pages: bool,
    /// Allow a larger nursery after sustained promotion on large JIT heaps.
    /// Save and restore snapshots with the same setting and heap budget.
    #[cfg(all(feature = "jit", target_os = "linux", target_arch = "x86_64"))]
    pub grow_nursery: bool,
    /// Let the nursery grow to one eighth of the heap cap (at most 32 MiB) while little survives.
    /// Save and restore snapshots with the same setting and heap budget. Ignored in a hardened cage.
    pub adaptive_nursery: bool,
    /// JS frame budget, rounded up to at least 8. Values above 65,536 are
    /// rejected. Wide frames can exhaust registers first. Native calls
    /// have an independent limit even when the JS stack is enlarged.
    pub max_frames: usize,
    pub fuel_budget: u64,
    pub nested_overdraw_cap: u64,
    pub lockdown: bool,
    pub allow_eval: bool,
    pub host_env: HostEnv,
    /// Optional named external native dispatchers pre-registered on the VM (used by IBS0 restore).
    pub external_natives: Vec<(&'static str, crate::ExternalNativeFn)>,
    /// Reserve a 44 GiB hardware-guarded virtual address cage (4 GiB usable + 40 GiB `PROT_NONE`
    /// trailing guard) on 64-bit Unix hosts for hardened multi-tenant isolation.
    ///
    /// @ref LLP 0015#41-t1b-in-cage-attacker-sandbox-model-primary-host-boundary — optional 44 GiB hardware-guarded VA cage
    pub hardened_va_cage: bool,
    /// Minimum `bound_callbacks` count before `alloc_gc` proactively triggers major GC compaction
    /// (default `16_384`; raise for high-throughput async hosts that run explicit off-path GC).
    pub callback_gc_threshold: usize,
}

impl Default for VmConfig {
    fn default() -> Self {
        Self {
            max_heap_bytes: DEFAULT_MAX_HEAP_BYTES,
            #[cfg(all(feature = "jit", target_os = "linux", target_arch = "x86_64"))]
            prefer_huge_pages: false,
            #[cfg(all(feature = "jit", target_os = "linux", target_arch = "x86_64"))]
            grow_nursery: false,
            adaptive_nursery: false,
            max_frames: DEFAULT_MAX_FRAMES,
            fuel_budget: u64::MAX,
            nested_overdraw_cap: DEFAULT_NESTED_OVERDRAW_CAP,
            lockdown: true,
            allow_eval: false,
            host_env: HostEnv::default(),
            external_natives: Vec::new(),
            hardened_va_cage: false,
            callback_gc_threshold: 16_384,
        }
    }
}

impl VmConfig {
    // @ref LLP 0028.003#2.1 — check the same old-space offsets before allocating the VM.
    pub(crate) fn heap_layout(&self) -> Result<ibex_heap::HeapLayout, &'static str> {
        if self.adaptive_nursery && !self.hardened_va_cage {
            return Heap::adaptive_layout(self.max_heap_bytes);
        }
        #[cfg(all(feature = "jit", target_os = "linux", target_arch = "x86_64"))]
        if self.grow_nursery && !self.hardened_va_cage {
            return Heap::growable_layout(self.max_heap_bytes);
        }
        Heap::compute_layout(self.max_heap_bytes)
    }

    fn new_heap(&self) -> Result<Heap, &'static str> {
        if self.adaptive_nursery && !self.hardened_va_cage {
            return Heap::new_with_adaptive_nursery(self.max_heap_bytes);
        }
        #[cfg(all(feature = "jit", target_os = "linux", target_arch = "x86_64"))]
        if self.grow_nursery && !self.hardened_va_cage {
            return Heap::new_with_nursery_growth(self.max_heap_bytes);
        }
        Heap::new_with_hardened_va(self.max_heap_bytes, self.hardened_va_cage)
    }
}

/// All intrinsic GC object roots held by a realm.
#[derive(Copy, Clone, Debug, Default)]
pub struct Intrinsics {
    pub global_obj: HeapPtr32,
    pub object_proto: HeapPtr32,
    pub array_proto: HeapPtr32,
    pub function_proto: HeapPtr32,
    pub string_proto: HeapPtr32,
    pub number_proto: HeapPtr32,
    pub boolean_proto: HeapPtr32,
    pub error_proto: HeapPtr32,
    pub type_error_proto: HeapPtr32,
    pub range_error_proto: HeapPtr32,
    pub reference_error_proto: HeapPtr32,
    pub syntax_error_proto: HeapPtr32,
    pub array_buffer_proto: HeapPtr32,
    pub uint8_array_proto: HeapPtr32,
    pub int32_array_proto: HeapPtr32,
    pub float64_array_proto: HeapPtr32,
    pub regexp_proto: HeapPtr32,
    pub promise_proto: HeapPtr32,
    pub map_proto: HeapPtr32,
    pub set_proto: HeapPtr32,
    pub weakmap_proto: HeapPtr32,
    pub weakset_proto: HeapPtr32,
    pub weakref_proto: HeapPtr32,
    pub symbol_proto: HeapPtr32,
    pub bigint_proto: HeapPtr32,
    pub date_proto: HeapPtr32,
    pub object_ctor: HeapPtr32,
    pub array_ctor: HeapPtr32,
    pub function_ctor: HeapPtr32,
    pub string_ctor: HeapPtr32,
    pub number_ctor: HeapPtr32,
    pub boolean_ctor: HeapPtr32,
    pub error_ctor: HeapPtr32,
    pub type_error_ctor: HeapPtr32,
    pub range_error_ctor: HeapPtr32,
    pub reference_error_ctor: HeapPtr32,
    pub syntax_error_ctor: HeapPtr32,
    pub math_obj: HeapPtr32,
    pub json_obj: HeapPtr32,
    pub date_obj: HeapPtr32,
    pub console_obj: HeapPtr32,
    pub array_buffer_ctor: HeapPtr32,
    pub uint8_array_ctor: HeapPtr32,
    pub int32_array_ctor: HeapPtr32,
    pub float64_array_ctor: HeapPtr32,
    pub regexp_ctor: HeapPtr32,
    pub promise_ctor: HeapPtr32,
    pub map_ctor: HeapPtr32,
    pub set_ctor: HeapPtr32,
    pub weakmap_ctor: HeapPtr32,
    pub weakset_ctor: HeapPtr32,
    pub weakref_ctor: HeapPtr32,
    pub symbol_ctor: HeapPtr32,
    pub bigint_ctor: HeapPtr32,
    pub proxy_ctor: HeapPtr32,
    pub reflect_obj: HeapPtr32,
    pub base_iter_proto: HeapPtr32,
    pub array_iter_proto: HeapPtr32,
    pub string_iter_proto: HeapPtr32,
    pub map_iter_proto: HeapPtr32,
    pub set_iter_proto: HeapPtr32,
    pub regexp_str_iter_proto: HeapPtr32,
    pub extra_ta_protos: [HeapPtr32; EXTRA_TA_COUNT],
    pub extra_ta_ctors: [HeapPtr32; EXTRA_TA_COUNT],
    pub typeof_strs: [HeapPtr32; 8],
}

const CORE_INTRINSICS: usize = 62;
const EXTRA_TA_COUNT: usize = 9;

impl Intrinsics {
    pub(crate) const EXTRA_CTORS_START: usize = CORE_INTRINSICS + EXTRA_TA_COUNT;
    pub(crate) const TYPEOF_START: usize = Self::EXTRA_CTORS_START + EXTRA_TA_COUNT;
    pub(crate) const SNAPSHOT_LEN: usize = Self::TYPEOF_START + 8;

    pub(crate) fn all_ptrs(&self) -> [HeapPtr32; CORE_INTRINSICS] {
        [
            self.global_obj,
            self.object_proto,
            self.array_proto,
            self.function_proto,
            self.string_proto,
            self.number_proto,
            self.boolean_proto,
            self.error_proto,
            self.type_error_proto,
            self.range_error_proto,
            self.reference_error_proto,
            self.syntax_error_proto,
            self.array_buffer_proto,
            self.uint8_array_proto,
            self.int32_array_proto,
            self.float64_array_proto,
            self.regexp_proto,
            self.promise_proto,
            self.map_proto,
            self.set_proto,
            self.weakmap_proto,
            self.weakset_proto,
            self.weakref_proto,
            self.symbol_proto,
            self.bigint_proto,
            self.date_proto,
            self.object_ctor,
            self.array_ctor,
            self.function_ctor,
            self.string_ctor,
            self.number_ctor,
            self.boolean_ctor,
            self.error_ctor,
            self.type_error_ctor,
            self.range_error_ctor,
            self.reference_error_ctor,
            self.syntax_error_ctor,
            self.math_obj,
            self.json_obj,
            self.date_obj,
            self.console_obj,
            self.array_buffer_ctor,
            self.uint8_array_ctor,
            self.int32_array_ctor,
            self.float64_array_ctor,
            self.regexp_ctor,
            self.promise_ctor,
            self.map_ctor,
            self.set_ctor,
            self.weakmap_ctor,
            self.weakset_ctor,
            self.weakref_ctor,
            self.symbol_ctor,
            self.bigint_ctor,
            self.proxy_ctor,
            self.reflect_obj,
            self.base_iter_proto,
            self.array_iter_proto,
            self.string_iter_proto,
            self.map_iter_proto,
            self.set_iter_proto,
            self.regexp_str_iter_proto,
        ]
    }

    fn all_ptrs_mut(&mut self) -> [&mut HeapPtr32; CORE_INTRINSICS] {
        [
            &mut self.global_obj,
            &mut self.object_proto,
            &mut self.array_proto,
            &mut self.function_proto,
            &mut self.string_proto,
            &mut self.number_proto,
            &mut self.boolean_proto,
            &mut self.error_proto,
            &mut self.type_error_proto,
            &mut self.range_error_proto,
            &mut self.reference_error_proto,
            &mut self.syntax_error_proto,
            &mut self.array_buffer_proto,
            &mut self.uint8_array_proto,
            &mut self.int32_array_proto,
            &mut self.float64_array_proto,
            &mut self.regexp_proto,
            &mut self.promise_proto,
            &mut self.map_proto,
            &mut self.set_proto,
            &mut self.weakmap_proto,
            &mut self.weakset_proto,
            &mut self.weakref_proto,
            &mut self.symbol_proto,
            &mut self.bigint_proto,
            &mut self.date_proto,
            &mut self.object_ctor,
            &mut self.array_ctor,
            &mut self.function_ctor,
            &mut self.string_ctor,
            &mut self.number_ctor,
            &mut self.boolean_ctor,
            &mut self.error_ctor,
            &mut self.type_error_ctor,
            &mut self.range_error_ctor,
            &mut self.reference_error_ctor,
            &mut self.syntax_error_ctor,
            &mut self.math_obj,
            &mut self.json_obj,
            &mut self.date_obj,
            &mut self.console_obj,
            &mut self.array_buffer_ctor,
            &mut self.uint8_array_ctor,
            &mut self.int32_array_ctor,
            &mut self.float64_array_ctor,
            &mut self.regexp_ctor,
            &mut self.promise_ctor,
            &mut self.map_ctor,
            &mut self.set_ctor,
            &mut self.weakmap_ctor,
            &mut self.weakset_ctor,
            &mut self.weakref_ctor,
            &mut self.symbol_ctor,
            &mut self.bigint_ctor,
            &mut self.proxy_ctor,
            &mut self.reflect_obj,
            &mut self.base_iter_proto,
            &mut self.array_iter_proto,
            &mut self.string_iter_proto,
            &mut self.map_iter_proto,
            &mut self.set_iter_proto,
            &mut self.regexp_str_iter_proto,
        ]
    }

    pub fn to_u32_vec(&self) -> Vec<u32> {
        let mut out = Vec::with_capacity(Self::SNAPSHOT_LEN);
        for p in self.all_ptrs() {
            out.push(p.offset());
        }
        for p in self.extra_ta_protos {
            out.push(p.offset());
        }
        for p in self.extra_ta_ctors {
            out.push(p.offset());
        }
        for s in self.typeof_strs {
            out.push(s.offset());
        }
        out
    }

    pub fn from_u32_slice(slice: &[u32]) -> Option<Self> {
        if slice.len() != Self::SNAPSHOT_LEN {
            return None;
        }
        let mut intr = Self::default();
        for (dst, &v) in intr.all_ptrs_mut().into_iter().zip(slice.iter()) {
            *dst = HeapPtr32::try_new(v)?;
        }
        for (i, &v) in slice[CORE_INTRINSICS..Self::EXTRA_CTORS_START].iter().enumerate() {
            intr.extra_ta_protos[i] = HeapPtr32::try_new(v)?;
        }
        for (i, &v) in slice[Self::EXTRA_CTORS_START..Self::TYPEOF_START].iter().enumerate() {
            intr.extra_ta_ctors[i] = HeapPtr32::try_new(v)?;
        }
        for (i, &v) in slice[Self::TYPEOF_START..].iter().enumerate() {
            intr.typeof_strs[i] = HeapPtr32::try_new(v)?;
        }
        Some(intr)
    }

    pub(crate) fn visit(&mut self, v: &mut dyn SlotVisitor) {
        for ptr in self.all_ptrs_mut() {
            v.visit_ptr(ptr);
        }
        for p in &mut self.extra_ta_protos {
            v.visit_ptr(p);
        }
        for p in &mut self.extra_ta_ctors {
            v.visit_ptr(p);
        }
        for s in &mut self.typeof_strs {
            v.visit_ptr(s);
        }
    }
}

impl VmRoots {
    // @ref LLP 0024#245-stack-traces — GC and stack capture see the same published prefix.
    pub(crate) fn compact_roots(&self, state: &VmState) -> &[u32] {
        let bytes = (state.lean_sp as usize).saturating_sub(state.lean_base as usize);
        let used = bytes / core::mem::size_of::<SmallValue>();
        &self.lean_roots[..used.min(self.lean_roots.len())]
    }

    fn sync_native_roots(&mut self, state: &VmState) {
        // @ref LLP 0032.000#24-active-prefix-jit_root_stack-gc-scan-cratesibex-vmsrcvm_configrs425-vmrs776 — sync live jit_root_stack watermark
        self.jit_root_active_len = if !state.jit_root_sp.is_null()
            && !self.jit_root_stack.is_empty()
        {
            let base = self.jit_root_stack.as_ptr() as usize;
            let sp = state.jit_root_sp as usize;
            sp.saturating_sub(base) / core::mem::size_of::<Value>()
        } else {
            0
        }
        .min(self.jit_root_stack.len());
        self.lean_active_len = self.compact_roots(state).len();
    }
}

impl RootVisitor for VmRoots {
    fn visit_roots(&mut self, v: &mut dyn SlotVisitor) {
        // 1. Visit active call frames and the contiguous live prefix of reg_stack.
        let mut reg_high_water = 0usize;
        let base_addr = self.reg_stack.as_ptr() as usize;
        for f in &mut self.frames[..self.active_frames] {
            v.visit_value(&mut f.closure);
            v.visit_value(&mut f.this_val);
            if !f.regs.is_null() {
                let start = (f.regs as usize - base_addr) / core::mem::size_of::<Value>();
                let end = start + (f.num_regs as usize);
                if end > reg_high_water {
                    reg_high_water = end;
                }
            }
        }
        let limit = reg_high_water.min(self.reg_stack.len());
        for slot in &mut self.reg_stack[..limit] {
            v.visit_value(slot);
        }
        // 2. Rust-side temporary GC handles.
        for h in &mut self.handles {
            v.visit_value(h);
        }
        #[cfg(feature = "host-source-text")]
        if let Some(gc) = &mut self.explicit_gc {
            for target in &mut gc.kept {
                v.visit_value(target);
            }
        }
        // 3. Realm intrinsics.
        self.intrinsics.visit(v);
        // 4. Cached atom string cells and single-char ASCII string singletons.
        v.visit_ptr_slice(&mut self.atoms.cells);
        v.visit_ptr(&mut self.empty_str);
        v.visit_ptr(&mut self.iter_proto);
        v.visit_ptr(&mut self.host_slots);
        v.visit_ptr_slice(&mut self.ascii_chars[..]);
        // 5. Lazily materialized module string cells across all loaded modules.
        for ms in &mut self.mod_strings {
            v.visit_ptr_slice(ms);
        }
        // 6. Pre-materialized object template slots across all loaded modules.
        for mod_tmpls in &mut self.obj_tmpl_slots {
            for tmpl in mod_tmpls {
                for sv in tmpl.iter_mut() {
                    v.visit_small_value(sv);
                }
            }
        }
        // 7. Pending exception & last throw-site identity (GC-relocated for async/Promise errors).
        v.visit_value(&mut self.pending_exception);
        v.visit_value(&mut self.last_throw_exc);
        // 8. Queued microtasks (Rust VecDeque + pure-C staging buffer).
        for job in &mut self.microtasks {
            v.visit_value(&mut job.callback);
            v.visit_value(&mut job.arg);
            v.visit_ptr(&mut job.child);
        }
        for job in self.c_microtasks.iter_mut() {
            v.visit_value(&mut job.callback);
            v.visit_value(&mut job.arg);
            v.visit_ptr(&mut job.child);
        }
        // 9. The minor collector visits new captures when their owners
        // are promoted. Major collection traces every capture that way.
        if !self.callback_gc.active {
            let prefix = self.bound_callbacks.len() - self.callback_gc.young_count();
            for cb in &mut self.bound_callbacks[..prefix] {
                cb.visit_slots(v);
            }
        }
        for (p, _) in &mut self.proto_root_shapes {
            v.visit_ptr(p);
        }
        // 10. Persistent Tier-3 HostRoot / HostPromise handles.
        for slot in &mut self.host_roots {
            if slot.live {
                v.visit_value(&mut slot.value);
            }
        }
        // 11. Internal Web Core realm bridge slots.
        for slot in &mut self.web_slots {
            v.visit_value(slot);
        }
        // 12. Bounded candidate unhandled rejected Promise pointers.
        for p in &mut self.unhandled_rejections {
            v.visit_ptr(p);
        }
        #[cfg(feature = "host-async-context")]
        if let Some(events) = &mut self.rejection_events {
            for (promise, context) in &mut events.pending {
                v.visit_ptr(promise);
                v.visit_value(context);
            }
            for promise in &mut events.handled {
                v.visit_ptr(promise);
            }
        }
        // 13. Realm-side ES2024 tagged-template object cache.
        for val in self.template_cache.values_mut() {
            v.visit_value(val);
        }
        // 14. Dedicated SSA/JIT GC-traced temporary root stack & prototype handles (`LLP 0029` §3.1/§3.4, `LLP 0032.000` §2.4).
        let jit_limit = self.jit_root_active_len.min(self.jit_root_stack.len());
        for slot in &mut self.jit_root_stack[..jit_limit] {
            v.visit_value(slot);
        }
        for slot in &mut self.lean_roots[..self.lean_active_len] {
            let mut value = SmallValue(*slot);
            v.visit_small_value(&mut value);
            *slot = value.0;
        }
        for p in &mut self.jit_handles {
            v.visit_ptr(p);
        }
        for (col, entries, _) in &mut self.active_coll_cursors {
            v.visit_ptr(col);
            v.visit_ptr(entries);
        }
    }

    fn begin_minor_gc(&mut self) {
        self.callback_gc.begin_minor(self.bound_callbacks.len());
    }

    fn on_promoted_native_fn(
        &mut self, builtin_id: u32, bound_cap: u32, visitor: &mut dyn SlotVisitor,
    ) -> bool {
        self.callback_gc.trace_promoted(&mut self.bound_callbacks, builtin_id, bound_cap, visitor)
    }

    fn finish_minor_gc(&mut self) -> (usize, Vec<u32>) {
        let gc = &mut self.callback_gc;
        if gc.young_count() == 0 {
            return (0, Vec::new());
        }
        let old_len = self.bound_callbacks.len();
        let result = gc.compact_young(&mut self.bound_callbacks);
        if old_len != self.bound_callbacks.len() {
            gc.begin_shared(
                &mut self.promise_settled,
                &mut self.combinator_remaining,
                &mut self.settled_pins,
                &mut self.counter_pins,
            );
            for cb in &mut self.bound_callbacks {
                gc.remap_shared(cb);
            }
            gc.finish_shared(true, &mut self.promise_settled, &mut self.combinator_remaining);
            self.bound_preset_bytes =
                crate::aux_budget::bound_callbacks_preset_bytes(&self.bound_callbacks);
        }
        result
    }

    fn visit_native_cursors(&mut self, f: &mut dyn FnMut(&mut HeapPtr32, &mut u32)) {
        for (_, entries, idx) in &mut self.active_coll_cursors {
            f(entries, idx);
        }
    }

    fn for_each_active_cursor_col(&self, f: &mut dyn FnMut(HeapPtr32)) {
        for &(col, _, _) in &self.active_coll_cursors {
            f(col);
        }
    }

    fn begin_major_gc(&mut self) {
        self.cap_table.begin_gc_mark();
        self.live_object_shapes.clear();
        self.live_object_shapes_committed = false;
        self.callback_gc.begin(
            &mut self.bound_callbacks,
            &mut self.promise_settled,
            &mut self.combinator_remaining,
            &mut self.settled_pins,
            &mut self.counter_pins,
        );
    }

    fn on_live_native_fn(
        &mut self,
        builtin_id: u32,
        bound_cap: &mut u32,
        visitor: &mut dyn SlotVisitor,
    ) {
        self.callback_gc
            .on_live_native_fn(builtin_id, bound_cap, visitor);
    }

    fn on_live_host_cap(&mut self, builtin_id: u32, slot: u32, aux: u16) {
        if builtin_id == crate::builtins::BuiltinId::InvokeHostCap as u32 {
            self.cap_table.mark_live(slot, aux);
        }
    }

    fn on_live_object_shape(&mut self, shape_id: u32) {
        let word = (shape_id >> 6) as usize;
        if word >= self.live_object_shapes.len() {
            self.live_object_shapes.resize(word + 1, 0);
        }
        self.live_object_shapes[word] |= 1u64 << (shape_id & 63);
    }

    fn finish_major_gc(&mut self, commit: bool) {
        if commit {
            self.cap_table.sweep_unmarked();
            self.live_object_shapes_committed = true;
        } else {
            self.live_object_shapes.clear();
            self.live_object_shapes_committed = false;
        }
        self.callback_gc.finish(
            commit,
            &mut self.bound_callbacks,
            &mut self.promise_settled,
            &mut self.combinator_remaining,
        );
        self.bound_preset_bytes =
            crate::aux_budget::bound_callbacks_preset_bytes(&self.bound_callbacks);
    }
}

unsafe extern "C" {
    pub(crate) fn ibex_dispatch_enter(
        state: *mut VmState,
        ip: *const u8,
        regs: *mut u64,
        cage: *mut u8,
        ics: *mut Pic4,
        budget: u32,
    ) -> i32;
    fn ibex_vm_laser_arith_dispatch_active() -> u32;
}

/// Returns true iff `dispatch.c` was compiled with `IBEX_LASER_ARITH_DISPATCH=1`
/// (Laser A3 inline arithmetic/bitwise/comparison/`IncDec`/`IncAndJLessN8` handlers).
pub fn laser_arith_dispatch_active() -> bool {
    unsafe { ibex_vm_laser_arith_dispatch_active() != 0 }
}

impl crate::vm::Vm {
    #[inline]
    pub(crate) unsafe fn alloc_1byte_fast(
        &mut self,
        bytes: &[u8],
        flags: u32,
    ) -> Result<HeapPtr32, ibex_heap::OutOfMemory> {
        debug_assert!((flags & !ibex_heap::FLAG_STR_ASCII) == 0);
        debug_assert!((flags & ibex_heap::FLAG_STR_ASCII) == 0 || crate::string::is_all_ascii(bytes));
        let len = bytes.len();
        if self.can_nursery_bump()
            && len <= ibex_heap::LARGE_PAYLOAD_THRESHOLD.saturating_sub(32)
        {
            let sz = ibex_heap::string_inline_size(len) as u32;
            let next = self.state.nursery_ptr.wrapping_add(sz);
            if next <= self.state.nursery_end {
                let off = self.state.nursery_ptr;
                self.state.nursery_ptr = next;
                self.heap.nursery_ptr = next;
                let ptr = HeapPtr32::new(off);
                unsafe {
                    let raw = self.state.cage_base.add(off as usize);
                    let cell = raw as *mut ibex_heap::StringInlineCell;
                    (*cell).header = ibex_heap::CellHeader::new(
                        ibex_heap::CellKind::StringInline,
                        flags,
                        0,
                        len as u32,
                    );
                    (*cell).hash = 0;
                    (*cell).byte_len = len as u32;
                    core::ptr::copy_nonoverlapping(
                        bytes.as_ptr(),
                        raw.add(core::mem::size_of::<ibex_heap::StringInlineCell>()),
                        len,
                    );
                }
                return Ok(ptr);
            }
        }
        self.sync_heap_from_state();
        let (prev_minor, prev_major) = (self.heap.minor_gcs, self.heap.major_gcs);
        let ptr = unsafe {
            crate::string::alloc_1byte_string_with_flags(
                &mut self.heap,
                bytes,
                flags,
                &mut self.roots,
            )
        }
        .inspect_err(|_| self.state.nursery_ptr = self.heap.nursery_ptr)?;
        self.after_gc_caches(prev_minor, prev_major);
        self.sync_state_from_heap();
        Ok(ptr)
    }
}

#[cfg(test)]
mod ascii_flag_and_atom_cache_tests {
    use crate::vm::{Vm, VmConfig};
    use ibex_compile::{CompileOptions, compile_source};
    use ibex_heap::{CellHeader, FLAG_STR_ASCII, FLAG_TWO_BYTE};
    use ibex_value::Value;

    fn str_flags(vm: &Vm, ptr: ibex_value::HeapPtr32) -> u32 {
        unsafe { (*(vm.heap.ptr_to_raw(ptr) as *const CellHeader)).flags() }
    }

    #[test]
    fn flag_str_ascii_stamping_and_concat_propagation() {
        for gc_stress in [false, true] {
            let mut vm = Vm::new(VmConfig::default()).unwrap();
            vm.heap.gc_stress = gc_stress;
            vm.state.gc_stress = u32::from(gc_stress);

            // Pure ASCII inline and external strings get FLAG_STR_ASCII.
            let s_ascii = vm.alloc_str("hello_ascii").unwrap();
            assert_ne!(str_flags(&vm, s_ascii) & FLAG_STR_ASCII, 0);

            let big_ascii = "a".repeat(20_000);
            let s_big_ascii = vm.alloc_ascii_owned(big_ascii.into_bytes()).unwrap();
            assert_ne!(str_flags(&vm, s_big_ascii) & FLAG_STR_ASCII, 0);

            // Latin-1 with high bytes (>= 0x80) and UTF-16 must NOT get FLAG_STR_ASCII.
            let s_latin1 = vm.alloc_ascii(b"caf\xe9").unwrap();
            assert_eq!(str_flags(&vm, s_latin1) & FLAG_STR_ASCII, 0);

            let big_latin1 = vec![0xe9u8; 20_000];
            let s_big_latin1 = vm.alloc_ascii_owned(big_latin1).unwrap();
            assert_eq!(str_flags(&vm, s_big_latin1) & FLAG_STR_ASCII, 0);

            let s_utf16 = vm.alloc_str("hi\u{2603}").unwrap();
            assert_ne!(str_flags(&vm, s_utf16) & FLAG_TWO_BYTE, 0);
            assert_eq!(str_flags(&vm, s_utf16) & FLAG_STR_ASCII, 0);

            // JS concat propagates FLAG_STR_ASCII iff both operands are ASCII (short <= 64 and medium > 64).
            let ibc = compile_source(
                r#"
                const a = "abc";
                const b = "def";
                const shortAscii = a + b;
                const medA = "x".repeat(40);
                const medB = "y".repeat(40);
                const medAscii = medA + medB;
                const mixed = "abc" + String.fromCharCode(0xe9);
                const repAsciiShort = "ab".repeat(12);
                const repAsciiLong = "ab".repeat(300);
                const repLatin1 = String.fromCharCode(0xe9).repeat(300);
                [shortAscii, medAscii, mixed, repAsciiShort, repAsciiLong, repLatin1];
                "#,
                &CompileOptions::default(),
            )
            .unwrap();
            let arr = vm.run_module(ibc).unwrap();
            let arr_ptr = arr.as_ptr().unwrap();
            let get_i = |vm: &Vm, i: usize| -> ibex_value::HeapPtr32 {
                crate::array::array_get(vm, arr_ptr, i).as_ptr().unwrap()
            };
            let p_short = get_i(&vm, 0);
            let p_med = get_i(&vm, 1);
            let p_mixed = get_i(&vm, 2);
            let p_rep_s = get_i(&vm, 3);
            let p_rep_l = get_i(&vm, 4);
            let p_rep_lat = get_i(&vm, 5);
            if !gc_stress {
                assert_ne!(str_flags(&vm, p_short) & FLAG_STR_ASCII, 0, "short concat C fast path");
                assert_ne!(str_flags(&vm, p_med) & FLAG_STR_ASCII, 0, "med concat C fast path");
                assert_ne!(str_flags(&vm, p_rep_s) & FLAG_STR_ASCII, 0, "short ascii repeat C fast path");
            }
            assert_eq!(vm.format_value(Value::from_string(p_short)), "abcdef");
            assert_eq!(vm.format_value(Value::from_string(p_med)).len(), 80);
            assert_eq!(str_flags(&vm, p_mixed) & FLAG_STR_ASCII, 0, "mixed concat gc_stress={gc_stress}");
            assert_ne!(str_flags(&vm, p_rep_l) & FLAG_STR_ASCII, 0, "long ascii repeat gc_stress={gc_stress}");
            assert_eq!(str_flags(&vm, p_rep_lat) & FLAG_STR_ASCII, 0, "latin1 repeat gc_stress={gc_stress}");
        }
    }

    #[test]
    fn intern_heap_string_cache_invalidates_across_gc_and_template_reset() {
        let mut vm = Vm::new(VmConfig::default()).unwrap();
        vm.heap.gc_stress = false;
        vm.state.gc_stress = 0;

        let s1 = vm.alloc_str("cached_key_one").unwrap();
        let r1 = vm.push_root(Value::from_string(s1));
        let a1 = unsafe { vm.roots.atoms.intern_heap_string(&vm.heap, s1) };
        let epoch0 = vm.heap.minor_gcs.wrapping_add(vm.heap.major_gcs);
        assert_eq!(vm.roots.atoms.last_heap_str, (epoch0, s1.raw(), a1));
        // Repeated lookup hits the cache and returns the same atom.
        let a1_hit = unsafe { vm.roots.atoms.intern_heap_string(&vm.heap, s1) };
        assert_eq!(a1_hit, a1);

        // Minor GC bumps gc_epoch and relocates s1; cache misses and re-populates.
        vm.sync_heap_from_state();
        vm.heap.collect_minor(&mut vm.roots).unwrap();
        vm.sync_state_from_heap();
        let s1_reloc = vm.root_at(r1).as_ptr().unwrap();
        let a1_after_gc = unsafe { vm.roots.atoms.intern_heap_string(&vm.heap, s1_reloc) };
        assert_eq!(a1_after_gc, a1);
        let epoch1 = vm.heap.minor_gcs.wrapping_add(vm.heap.major_gcs);
        assert_ne!(epoch1, epoch0);
        assert_eq!(vm.roots.atoms.last_heap_str, (epoch1, s1_reloc.raw(), a1));
        vm.pop_roots(r1);

        // Template capture clears the template's cache and reset clears the VM's cache.
        let tmpl = vm.capture_realm_template().unwrap();
        vm.reset_from_template(&tmpl).unwrap();
        assert_eq!(vm.roots.atoms.last_heap_str, (u64::MAX, 0, 0));

        // Interning a different string at a fresh nursery slot must never return a stale atom.
        let s2 = vm.alloc_str("different_key_two").unwrap();
        let a2 = unsafe { vm.roots.atoms.intern_heap_string(&vm.heap, s2) };
        assert_ne!(a2, a1);
        assert_eq!(vm.roots.atoms.get_str(a2), "different_key_two");
    }

    #[test]
    fn snapshot_validate_rejects_forged_flag_str_ascii() {
        let mut vm = Vm::new(VmConfig { lockdown: false, ..VmConfig::default() }).unwrap();
        let ibc = compile_source(
            r#"
            globalThis.__latin1 = String.fromCharCode(0xe9, 0xe8, 0xe0, 0xfc);
            globalThis.__utf16 = "hi\u2603!";
            globalThis.__extLatin1 = String.fromCharCode(0xe9).repeat(20000);
            globalThis.__slice = ("0123456789abcdef".repeat(200)).slice(10, 200);
            "#,
            &CompileOptions::default(),
        )
        .unwrap();
        vm.run_module(ibc).unwrap();

        // Clean snapshot round-trips (including legitimate FLAG_STR_ASCII cells).
        let clean = vm.save_snapshot().unwrap();
        let cap = 64 * 1024 * 1024;
        assert!(Vm::from_snapshot(&clean, cap).is_ok());

        for name in ["__latin1", "__utf16", "__extLatin1", "__slice"] {
            let mut bad_vm = Vm::from_snapshot(&clean, cap).unwrap();
            let g = Value::from_object(bad_vm.roots.intrinsics.global_obj);
            let atom = bad_vm.roots.atoms.intern(name);
            let p = crate::object::get_prop_by_atom(&mut bad_vm, g, atom)
                .as_ptr()
                .unwrap();
            unsafe {
                let hdr = bad_vm.heap.ptr_to_raw(p) as *mut CellHeader;
                (*hdr).meta |= FLAG_STR_ASCII;
            }
            let forged = bad_vm.save_snapshot().unwrap();
            let res = Vm::from_snapshot(&forged, cap);
            assert!(res.is_err(), "forged FLAG_STR_ASCII on {name} must fail snapshot restore");
        }
    }
}
