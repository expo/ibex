# LLP 0038: React Native JSI Bridge (`ibex-jsi`)

**Type:** RFC
**Status:** Implemented
**Systems:** JSI, VM, Heap
**Author:** Tomasz Sapeta
**Date:** 2026-12-23
**Related:** LLP 0001, LLP 0005.005, LLP 0006.005, LLP 0013

---

## 1. Architecture

`crates/ibex-jsi` exposes `ibex-vm` as a `facebook::jsi::Runtime` for React Native (0.89+) and Expo SDK 59+ while keeping the Rust static library (`libibex_jsi.a`) completely independent of React Native C++ headers and ABI:

- **Rust C ABI (`crates/ibex-jsi/src/`, `include/ibex_jsi.h`):** compiles once per target architecture into `IbexJSICore.xcframework` (`aarch64-apple-ios` device + `aarch64-apple-ios-sim` simulator, plus `x86_64-apple-ios` when that Rust target is installed, and optional macOS `arm64`) with zero C++ header dependencies.
- **C++ JSI adapter (`cpp/IbexRuntime.cpp`, `cpp/IbexRuntimeHost.cpp`, `cpp/IbexRuntimeObjects.cpp`, `cpp/HandlePool.h`, `cpp/FastView.h`, `cpp/IbexRuntimeInternal.h`, `cpp/include/ibex/IbexRuntime.h`):** subclasses `facebook::jsi::Runtime` and compiles against whatever React Native headers the consuming app links via CocoaPods (`IbexJSI.podspec`) or SwiftPM (`Package.swift`).
- **Pre-verified scripts, `IBXB` bundles, and zero-copy loading:** `ibex_jsi_eval_buffer` and `ibex_jsi_prepare_buffer` wrap externally owned immutable `.ibc` (`IBC0`) or multi-chunk `IBXB` v1 (`ibex_bc::bundle`) buffers in `ibex_vm::modules_rt::ModuleBytes::from_external` (`LLP 0001 §3.4`) without copying bytecode into dirty heap pages; each chunk is sliced zero-copy (`ModuleBytes::slice`) and header-verified up front. `IbexJsiPreparedScript` holds one or more shared `ibex_vm::VerifiedModule` instances and runs via `Vm::run_verified_script(..., false)` with zero bytecode cloning and no redundant verification. The default `compiler` feature supports Metro/development source evaluation (splitting oversized bundles via `ibex_compile::compile_script_chunks`) and `expo-modules-jsi` tests; release apps shipping precompiled `.ibc`/`IBXB` bytecode build with `--no-default-features --features intl,web-apis` (`--no-compiler`).

---

## 2. C ABI Ownership Rules

Every value and pointer crossing `ibex_jsi.h` obeys a single ownership rule per category:

1. **Opaque handles (`IbexJsiHandle`):** non-zero `u64` encoding either a generational `ibex_vm::HostRoot` (`(((generation & 0x7FFF_FFFF) << 32) | (index + 1))`, with bit 63 always clear) or a direct C++ slab handle (`(1 << 63) | (slab_id << 32) | idx`, where bit 63 is `IBEX_JSI_SLAB_HANDLE_BIT`). Functions writing `out: *mut IbexJsiHandle` or `out: *mut IbexJsiValue` (when `kind` is `IBEX_JSI_SYMBOL..=IBEX_JSI_OBJECT`) transfer handle ownership to the caller. Input arguments (`IbexJsiHandle`, `IbexJsiValue`) are borrowed by Rust, except for callback arguments (`this_val`, `args[i]`, non-zero `prop_name` in `HostFunction` / `HostObject` trampolines) whose handle ownership transfers to the C++ trampoline.
2. **Heap-allocated buffers (`IbexJsiBytes`, `IbexJsiUtf16`, `IbexJsiError`):** owned by the receiver until freed via `ibex_jsi_bytes_free`, `ibex_jsi_utf16_free`, or `ibex_jsi_error_free`. Zero-copy UTF-8 views (`ibex_jsi_atom_utf8_view`, `ibex_jsi_string_utf8_view`) borrow VM memory until the next mutating call on that runtime.
3. **Native pointers with `destroy_fn` (`HostFunction`, `HostObject`, `NativeState`, `MutableBuffer`):** **on any non-`IBEX_JSI_OK` return, the caller retains ownership of the native pointer and Rust MUST NOT invoke `destroy_fn`.** Rust installs `CppOwnerGuard` (or arms a disarmed guard) only after every fallible allocation, attachment, and tracking step has succeeded. On `IBEX_JSI_OK`, ownership transfers to Rust, which invokes `destroy_fn(ptr)` exactly once when replaced, collected by GC, or when the runtime is destroyed.
4. **Zero-copy external bytecode buffers (`ibex_jsi_eval_buffer`, `ibex_jsi_prepare_buffer`):** unlike `HostFunction`/`HostObject`/`NativeState`/`MutableBuffer`, when `drop_fn` is non-null Rust unconditionally takes ownership of `(drop_fn, drop_ctx)` on entry (backing an `Arc`-shared `ModuleBytes::from_external` that may be retained by already-loaded chunks even if a later chunk throws). `drop_fn(drop_ctx)` must be thread-safe and non-unwinding (since `IbexJsiPreparedScript` can be shared and freed across threads), and runs once no prepared script or loaded module references the buffer, or immediately before returning on any error (including invalid arguments). The underlying bytes must remain immutable for the lifetime of the buffer (`LLP 0001 §3.4`).
5. **Prepared scripts (`IbexJsiPreparedScript`):** immutable and runtime-independent after `ibex_jsi_prepare` / `ibex_jsi_prepare_buffer`; freed by the caller via `ibex_jsi_prepared_free`.

---

## 3. Threading and Re-entrancy

- **Single-threaded VM access:** `IbexJsiRuntime` is not thread-safe for JS operations, matching `facebook::jsi::Runtime`. All mutating or reading C ABI calls must be serialized on the JS thread (or externally synchronized by the host).
- **Cross-thread and post-teardown handle release:** `jsi::PointerValue::invalidate()` may run on arbitrary C++ threads or after `~IbexRuntime()`. Owned C++ handle nodes live in fixed-address `HandlePool` slabs registered directly with the VM via `Vm::register_ext_root_slab`. By default (`IbexRuntimeConfig::bindToCreatingThread = false`), `HandlePool` starts unbound and uses shared nodes exclusively, which is safe for factory-thread construction and serial dispatch queues whose OS thread varies between blocks. Hosts with a dedicated JS thread permanently bind the lock-free owner fast path once (with no rebinding) either via `bindToCreatingThread = true` or by calling `bindIbexRuntimeToCurrentThread(runtime)` on the JS thread (`RCTIbexInstance` binds from `JSRuntime::unstable_initializeOnJsThread()`). Serialized JS execution on another thread while the bound JS thread is blocked (such as React Native's synchronous main-thread `RuntimeScheduler::executeNowOnTheSameThread`) allocates shared nodes and leaves queued owner-node drops in `remoteDrops_` for the bound JS thread to drain when it resumes. Non-owner and unbound drops never mutate `rawValue` while the runtime is alive (avoiding races with GC slab updates); every cold drop enqueues onto `HandlePool::remoteDrops_` and is cleared and recycled during serialized JS-thread drains (`drainMicrotasks`, `eval`, GC, or handle refill), or detaches cleanly once `~IbexRuntime()` unregisters slabs. Legacy C ABI `HostRoot` handles pack 31-bit generations (leaving bit 63 reserved for `SLAB_HANDLE_BIT`) and support cross-thread release via `Arc<IbexJsiHandleSink>` (`ibex_jsi_sink_release_handle`).
- **Re-entrant callbacks and native stack bounds:** When the VM invokes a `HostFunction` or `HostObject` hook, Rust stores the live `&mut Vm` pointer in `IbexJsiRuntime::active_vm` for the callback's dynamic extent (`with_active_vm`) so nested C++ JSI calls reuse that `&mut Vm` without aliasing `UnsafeCell<Vm>`. Native stack overflow on small JS threads (such as React Native's 1 MiB iOS JS thread) is guarded by `ibex-vm`'s thread stack reserve (`LLP 0019.003 §3.5`), which `ibex-jsi` also checks on direct `HostFunction` and `HostObject` entry points so endless recursion throws `RangeError` instead of crashing.
- **Ordered runtime teardown (`destroy_runtime`):** closes `IbexJsiHandleSink` (turning subsequent late releases into no-ops), clears `active_vm`, detaches VM backrefs (`set_fast_ext_call(0, None, null_mut())`, `native_proxy_hooks`, `host_native_state`), and drops `IbexJsiRuntime` (dropping `Vm` and its `CapTable` before remaining `CppOwnerGuard` tables). `destroy_fn` callbacks run during teardown and must not re-enter the VM.

---

## 4. GC Reclamation and Finalization

- **Handle rooting:** C++ `HandlePool` slabs and borrowed callback slots are traced directly by the GC via `Vm::register_ext_root_slab` (clearing `rawValue` to `Value::UNDEFINED` on recycle). Legacy opaque `IbexJsiHandle`s remain pinned as `HostRoot`s until unpinned via `ibex_jsi_release_handles_batch` or `IbexJsiHandleSink`. `IbexRuntime` also avoids pinning `global()` (cached owned node) and ASCII/UTF-8 `PropNameID`s that resolve directly to VM atoms.
- **`NativeState` (`CapTable`) and old-gen compaction:** plain `CellKind::Object` native states attach through `Vm::attach_host_data` (a disarmed `NativeStateBox` is attached first and armed only after success) and mirror `(ptr, gen_tag)` into `IbexJsiRuntime::fast_native_states` (cleared in `NativeStateBox::drop`) so C++ `hasNativeState` / `getNativeState` resolve non-dictionary shapes without crossing FFI. Setting or unsetting native state on a `Proxy`/`HostObject` or a frozen object (`FLAG_FROZEN`) throws `TypeError` without modifying existing state and leaves ownership of any incoming pointer with the caller. `ibex_jsi_runtime_create` raises `CapTable`'s hard limit to `1,048,576` live entries and sets `set_cap_gc_floor(16_384)` (with minor-GC reclamation of young slots and geometric major-GC reclamation for tenured entries), disables adaptive nursery growth, and sets `Heap::set_old_compact_floor` (`16..=24 MiB`, capped at half `max_heap_bytes`) so mobile `phys_footprint` stays bounded without unnecessary compaction during startup. Non-plain objects (`Function`, `Array`, `TypedArray`, `ArrayBuffer`) fall back to `WeakRef` entries in `fallback_native_states`.
- **`HostObject`, `HostFunction`, `MutableBuffer`, and fallback `NativeState` (`WeakRef` tables):**
  - `HostObject` wraps a `ProxyCell` marked with `FLAG_PROXY_HOST` whose target stores a SMI slot index in inline slot 0. Property gets and sets dispatch directly through `Vm::host_ext.native_proxy_hooks` into `IbexJsiRuntime::host_obj_slots` without JS trap overhead, while `ownKeys`/`has`/`getOwnPropertyDescriptor` use the shared Proxy handler.
  - `HostFunction` dispatches through up to 8 `ExternalNativeFn` buckets (`262,136` concurrent live functions) in `host_fn_buckets`.
  - All four tables pair each slot with a pinned `WeakRef` (`HostRoot`) and a `CppOwnerGuard`. Because normal `collect_major()` preserves `WeakRef` targets during a JS turn (LLP 0005.005), `IbexJsiRuntime` clears and sweeps weak-table entries between turns (`active_frames == 0`, no pending microtasks) when `live_weak_resources` hits its geometric threshold (starting at `4,096`, doubling on surviving count), on explicit GC (`collectGarbage`), or before failing an allocation with OOM (`try_reclaim_before_oom`), returning freed slot indices to the tables' free lists; normal major GCs below threshold reap only EPT-backed `MutableBuffer` tokens without modifying `weak_sweep_threshold`.
- **Array integrity invariants:** `ibex_jsi_array_set` and `ibex_jsi_array_push` take the direct `ArrayCell` fast path only when the array is unfrozen, has no auxiliary `props` cell (which guarantees extensibility, writable `length`, and no per-index read-only/accessor descriptors), and has an unmodified standard prototype chain when adding elements. Frozen, sealed, non-extensible, non-writable-`length`, or `Proxy` arrays fall back to strict ES property assignment / `BuiltinId::ArrayPush` and throw `TypeError`.

---

## 5. Non-Goals & Constraints

- `crates/ibex-jsi` must never depend on React Native C++ headers or `cxx`/`bindgen` at Cargo build time.
- The crate must compile and pass its non-source tests with `--no-default-features --features intl,web-apis` (precompiled `.ibc` only, no runtime compiler).
- `ibex-jsi` disables `VmConfig::lockdown` by default because React Native polyfills mutate intrinsics during bundle startup; integrity checks on frozen/sealed user objects remain strictly enforced.
