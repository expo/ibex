#ifndef IBEX_JSI_H
#define IBEX_JSI_H

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

#define IBEX_JSI_ABI_VERSION 1u
#define IBEX_JSI_SLAB_HANDLE_BIT (UINT64_C(1) << 63)

typedef struct IbexJsiRuntime IbexJsiRuntime;
typedef struct IbexJsiHandleSink IbexJsiHandleSink;
typedef struct IbexJsiPreparedScript IbexJsiPreparedScript;

typedef uint64_t IbexJsiHandle;

enum IbexJsiValueKind {
  IBEX_JSI_UNDEFINED = 0,
  IBEX_JSI_NULL = 1,
  IBEX_JSI_BOOL = 2,
  IBEX_JSI_NUMBER = 3,
  IBEX_JSI_SYMBOL = 4,
  IBEX_JSI_BIGINT = 5,
  IBEX_JSI_STRING = 6,
  IBEX_JSI_OBJECT = 7,
  IBEX_JSI_GLOBAL = 8,
  /* Raw 64-bit Ibex Value bits in data.handle (valid until next GC; used on fast return path). */
  IBEX_JSI_RAW_VALUE = 9,
  /* OR'd onto SYMBOL..OBJECT when data.handle refers to a borrowed callback root slot. */
  IBEX_JSI_BORROWED_FLAG = 0x100u,
};

/* Direct read/write view into pinned VM tables for zero-FFI C++ fast paths on the runtime thread. */
typedef struct IbexJsiFastView {
  uint8_t* host_roots_ptr;
  size_t host_roots_len;
  size_t host_root_stride;
  size_t host_root_val_offset;
  uint8_t* const* cage_base_ptr;
  const uint32_t* nursery_start_ptr;
  const uint32_t* nursery_end_ptr;
  uint32_t* nursery_ptr_ptr;
  uint32_t* heap_nursery_ptr_ptr;
  const uint32_t* state_nursery_end_ptr;
  const bool* gc_stress_ptr;
  const uint32_t* object_proto_ptr;
  const uint32_t* array_proto_ptr;
  const uint32_t* promise_proto_ptr;
  const uint32_t* proto_epoch_ptr;
  const uint32_t* cached_proto_ptr_ptr;
  const uint32_t* cached_proto_shape_ptr;
  const uint64_t* cached_proto_gc_ptr;
  const uint64_t* minor_gcs_ptr;
  const uint64_t* major_gcs_ptr;
  uint8_t* const* ept_entries_ptr;
  const uint32_t* ept_len_ptr;
  const uint32_t* c_microtasks_len_ptr;
  const uint32_t* rust_microtasks_len_ptr;
  const uint32_t* global_obj_ptr;
  void** active_vm_ptr;
  size_t* cb_depth_ptr;
  const bool* heap_oom_ptr;
  const bool* heap_corrupt_ptr;
  const bool* atoms_oom_ptr;
  const bool* remembered_overflow_ptr;
  const uint32_t* uint8_array_proto_ptr;
  const void* const* native_state_slots_ptr;
  const size_t* native_state_slots_len_ptr;
  const size_t* fallback_native_state_count_ptr;
  uint32_t default_obj_shape;
  uint32_t then_encoded_atom;
  uint32_t global_slot_idx;
  uint32_t _pad;
} IbexJsiFastView;

typedef struct IbexJsiValue {
  uint32_t kind;
  uint32_t _pad;
  union {
    bool boolean;
    double number;
    IbexJsiHandle handle;
  } data;
} IbexJsiValue;

enum IbexJsiStatus {
  IBEX_JSI_OK = 0,
  IBEX_JSI_ERR_JS = 1,
  IBEX_JSI_ERR_NATIVE = 2,
};

enum IbexJsiErrorKind {
  IBEX_JSI_ERROR_ERROR = 0,
  IBEX_JSI_ERROR_EVAL = 1,
  IBEX_JSI_ERROR_RANGE = 2,
  IBEX_JSI_ERROR_REFERENCE = 3,
  IBEX_JSI_ERROR_SYNTAX = 4,
  IBEX_JSI_ERROR_TYPE = 5,
  IBEX_JSI_ERROR_URI = 6,
};

typedef struct IbexJsiError {
  uint32_t status;
  uint32_t _pad;
  IbexJsiValue js_error;
  char* message;
  size_t message_len;
} IbexJsiError;

typedef struct IbexJsiBytes {
  uint8_t* data;
  size_t len;
} IbexJsiBytes;

typedef struct IbexJsiUtf16 {
  uint16_t* data;
  size_t len;
} IbexJsiUtf16;

typedef void (*IbexJsiDestroyFn)(void* user_data);

typedef void (*IbexJsiHostFnCall)(
    void* user_data,
    IbexJsiValue this_val,
    const IbexJsiValue* args,
    size_t arg_count,
    IbexJsiValue* out_result,
    IbexJsiError* out_err);

typedef void (*IbexJsiHostObjGetFn)(
    void* user_data,
    IbexJsiHandle prop_name,
    uint32_t prop_atom,
    IbexJsiValue* out_result,
    IbexJsiError* out_err);

typedef void (*IbexJsiHostObjSetFn)(
    void* user_data,
    IbexJsiHandle prop_name,
    uint32_t prop_atom,
    IbexJsiValue value,
    IbexJsiError* out_err);

typedef void (*IbexJsiHandlePushFn)(void* list_ctx, IbexJsiHandle handle);

typedef void (*IbexJsiHostObjKeysFn)(
    void* user_data,
    void* list_ctx,
    IbexJsiHandlePushFn push_handle,
    IbexJsiError* out_err);

typedef void (*IbexJsiStringDataCb)(
    void* ctx,
    bool ascii,
    const void* data,
    size_t num);

/* Lifecycle & handle sink */
IbexJsiRuntime* ibex_jsi_runtime_create(size_t max_heap_bytes);
void ibex_jsi_runtime_destroy(IbexJsiRuntime* rt);

/* Writes the locale of the user, without a NUL, and returns its length. Returns 0 if there is none.
 * The locale is a BCP 47 tag or an `NSLocale` identifier. It is ignored if it is longer than
 * `capacity`. The runtime calls the function each time a script needs the default locale, on the
 * thread that runs the script. The function must not throw, and must not use the runtime. */
typedef size_t (*IbexJsiLocaleFn)(char* out, size_t capacity);
void ibex_jsi_set_locale_fn(IbexJsiRuntime* rt, IbexJsiLocaleFn locale);

/* The options of `Intl.Collator`. The `locale` has no NUL. It is a BCP 47 tag that can select a
 * special order: `de-u-co-phonebk`, or `de-u-co-search` for a search. */
typedef struct {
  const char* locale;
  size_t locale_len;
  uint8_t sensitivity; /* 0 base, 1 accent, 2 case, 3 variant */
  uint8_t case_first; /* 0 false, 1 upper, 2 lower */
  bool numeric;
  bool ignore_punctuation;
} IbexJsiCollatorOptions;

/* Returns null if the platform has no collator for the options. */
typedef void* (*IbexJsiCollatorCreateFn)(void* context, const IbexJsiCollatorOptions* options);
/* Returns a negative number, 0 or a positive number. */
typedef int32_t (*IbexJsiCollatorCompareFn)(
    void* collator,
    const uint16_t* left,
    size_t left_len,
    const uint16_t* right,
    size_t right_len);
typedef void (*IbexJsiCollatorDestroyFn)(void* collator);

/* Gives `Intl.Collator` and `localeCompare` the collators of the platform. Call it before the first
 * script. The runtime calls the functions on the thread that runs the script, and destroys all
 * collators at the latest in `ibex_jsi_runtime_destroy`. The functions must not throw, and must not
 * use the runtime. If one of them is null, there is no `Intl.Collator`. A library with the ICU4X data
 * (`--collator-data`) ignores the functions. */
void ibex_jsi_set_collator_fns(
    IbexJsiRuntime* rt,
    void* context,
    IbexJsiCollatorCreateFn create,
    IbexJsiCollatorCompareFn compare,
    IbexJsiCollatorDestroyFn destroy);
IbexJsiHandleSink* ibex_jsi_runtime_clone_sink(const IbexJsiRuntime* rt);
void ibex_jsi_sink_release_handle(
    const IbexJsiHandleSink* sink,
    IbexJsiHandle handle);
void ibex_jsi_sink_free(IbexJsiHandleSink* sink);
void ibex_jsi_runtime_collect_garbage(IbexJsiRuntime* rt);
IbexJsiHandle ibex_jsi_clone_handle(IbexJsiRuntime* rt, IbexJsiHandle handle);
void ibex_jsi_release_handles_batch(
    IbexJsiRuntime* rt,
    const IbexJsiHandle* handles,
    size_t count);

/* Error and buffer ownership */
void ibex_jsi_error_set_native(
    IbexJsiError* err,
    const char* msg,
    size_t len);
void ibex_jsi_error_set_js(IbexJsiError* err, IbexJsiValue js_err);
void ibex_jsi_error_free(IbexJsiError* err);
void ibex_jsi_bytes_free(IbexJsiBytes bytes);
void ibex_jsi_utf16_free(IbexJsiUtf16 buf);

/* Evaluation, prepared scripts, microtasks, global */
uint32_t ibex_jsi_eval(
    IbexJsiRuntime* rt,
    const uint8_t* data,
    size_t len,
    const char* source_url,
    size_t source_url_len,
    IbexJsiValue* out,
    IbexJsiError* err);
/* Zero-copy evaluation for immutable external `.ibc` / `IBXB` buffers.
 * When `drop_fn` is non-null, Rust unconditionally takes ownership of `(drop_fn, drop_ctx)`
 * on entry and invokes `drop_fn(drop_ctx)` once no loaded module references the buffer
 * (or immediately before returning on any error, including invalid arguments).
 * `drop_fn(drop_ctx)` must be thread-safe and must not unwind (`ModuleBytes::from_external`). */
uint32_t ibex_jsi_eval_buffer(
    IbexJsiRuntime* rt,
    const uint8_t* data,
    size_t len,
    IbexJsiDestroyFn drop_fn,
    void* drop_ctx,
    const char* source_url,
    size_t source_url_len,
    IbexJsiValue* out,
    IbexJsiError* err);
IbexJsiPreparedScript* ibex_jsi_prepare(
    IbexJsiRuntime* rt,
    const uint8_t* data,
    size_t len,
    const char* source_url,
    size_t source_url_len,
    IbexJsiError* err);
/* Zero-copy preparation for immutable external `.ibc` / `IBXB` buffers.
 * Same unconditional, thread-safe, non-unwinding `(drop_fn, drop_ctx)` contract as
 * `ibex_jsi_eval_buffer` (a prepared script may be shared and freed across threads). */
IbexJsiPreparedScript* ibex_jsi_prepare_buffer(
    IbexJsiRuntime* rt,
    const uint8_t* data,
    size_t len,
    IbexJsiDestroyFn drop_fn,
    void* drop_ctx,
    const char* source_url,
    size_t source_url_len,
    IbexJsiError* err);
uint32_t ibex_jsi_eval_prepared(
    IbexJsiRuntime* rt,
    const IbexJsiPreparedScript* script,
    IbexJsiValue* out,
    IbexJsiError* err);
void ibex_jsi_prepared_free(IbexJsiPreparedScript* script);
/* Begin asynchronous read-only mmap + parallel Stage-2 verification of an immutable `.ibc` or
 * `IBXB` bundle file on background threads so a subsequent `ibex_jsi_eval_buffer`,
 * `ibex_jsi_eval`, `ibex_jsi_prepare_buffer`, or `ibex_jsi_prepare` call with byte-for-byte
 * identical bytes reuses every chunk verified by the time it runs without blocking on unfinished
 * workers during evaluation. For chunks still pending or in progress at eval time, eval hands off
 * a live background verification handle so background workers may continue verifying after eval
 * returns and upgrade the loaded module in place until completion, eval error, or runtime
 * teardown. Non-blocking and idempotent for the same unchanged file; returns true if a prewarm
 * job is active. The file must remain immutable from this call while the job remains cached (even
 * if never consumed by a runtime, until evicted or cleared and any active workers finish exiting)
 * and through the lifetime of any runtime or prepared script that uses it. Runtime teardown does
 * not wait for active workers, so they can read the file until they finish their current chunk. */
bool ibex_jsi_prewarm_file(const char* path, size_t path_len);
/* Begin asynchronous parallel Stage-1 + Stage-2 verification of an immutable external `.ibc` or
 * `IBXB` buffer (such as an Android `AAsset` buffer from `AAsset_getBuffer`).
 * When `drop_fn` is non-null, Rust unconditionally takes ownership of `(drop_fn, drop_ctx)` on
 * entry and invokes `drop_fn(drop_ctx)` once no cached job, active prewarm worker, runtime, or
 * prepared script references the buffer (or immediately before returning false on invalid
 * arguments, non-bytecode input, or thread-spawn failure). `drop_fn(drop_ctx)` must be
 * thread-safe and must not unwind (`ModuleBytes::from_external`). When `drop_fn` is null, Rust
 * copies the bytes before returning. Replaces and cancels any previously cached prewarm job. */
bool ibex_jsi_prewarm_buffer(
    const uint8_t* data,
    size_t len,
    IbexJsiDestroyFn drop_fn,
    void* drop_ctx);
/* Evict the unconsumed cached prewarm job and signal asynchronous cancellation. Returns
 * immediately without waiting for active background workers to finish their current chunk and
 * release the mapping. Does not cancel a job already claimed by a runtime; runtime teardown
 * cancels claimed jobs. */
void ibex_jsi_clear_prewarm_cache(void);
uint32_t ibex_jsi_queue_microtask(
    IbexJsiRuntime* rt,
    IbexJsiHandle func,
    IbexJsiError* err);
uint32_t ibex_jsi_drain_microtasks(
    IbexJsiRuntime* rt,
    int32_t max_hint,
    bool* out_drained,
    IbexJsiError* err);
IbexJsiHandle ibex_jsi_global(IbexJsiRuntime* rt);

/* Strings, PropNameID, Symbol, BigInt, JSON */
uint32_t ibex_jsi_string_from_ascii(
    IbexJsiRuntime* rt,
    const char* data,
    size_t len,
    IbexJsiHandle* out,
    IbexJsiError* err);
uint32_t ibex_jsi_string_from_utf8(
    IbexJsiRuntime* rt,
    const uint8_t* data,
    size_t len,
    IbexJsiHandle* out,
    IbexJsiError* err);
uint32_t ibex_jsi_string_from_utf16(
    IbexJsiRuntime* rt,
    const uint16_t* data,
    size_t len,
    IbexJsiHandle* out,
    IbexJsiError* err);
IbexJsiBytes ibex_jsi_string_utf8(IbexJsiRuntime* rt, IbexJsiHandle str);
bool ibex_jsi_string_utf8_view(
    IbexJsiRuntime* rt,
    IbexJsiHandle str,
    const uint8_t** out_ptr,
    size_t* out_len);
IbexJsiUtf16 ibex_jsi_string_utf16(IbexJsiRuntime* rt, IbexJsiHandle str);
size_t ibex_jsi_string_length(IbexJsiRuntime* rt, IbexJsiHandle str);
void ibex_jsi_string_get_data(
    IbexJsiRuntime* rt,
    IbexJsiHandle str,
    void* ctx,
    IbexJsiStringDataCb cb);

uint32_t ibex_jsi_propname_from_ascii(
    IbexJsiRuntime* rt,
    const char* data,
    size_t len,
    IbexJsiHandle* out,
    IbexJsiError* err);
uint32_t ibex_jsi_propname_from_utf8(
    IbexJsiRuntime* rt,
    const uint8_t* data,
    size_t len,
    IbexJsiHandle* out,
    IbexJsiError* err);
uint32_t ibex_jsi_propname_from_utf16(
    IbexJsiRuntime* rt,
    const uint16_t* data,
    size_t len,
    IbexJsiHandle* out,
    IbexJsiError* err);
IbexJsiHandle ibex_jsi_propname_from_string(
    IbexJsiRuntime* rt,
    IbexJsiHandle str);
IbexJsiHandle ibex_jsi_propname_from_symbol(
    IbexJsiRuntime* rt,
    IbexJsiHandle sym);
IbexJsiBytes ibex_jsi_propname_utf8(IbexJsiRuntime* rt, IbexJsiHandle prop);
IbexJsiUtf16 ibex_jsi_propname_utf16(IbexJsiRuntime* rt, IbexJsiHandle prop);
void ibex_jsi_propname_get_data(
    IbexJsiRuntime* rt,
    IbexJsiHandle prop,
    void* ctx,
    IbexJsiStringDataCb cb);
bool ibex_jsi_propname_compare(
    IbexJsiRuntime* rt,
    IbexJsiHandle a,
    IbexJsiHandle b);

/* Atom-backed PropNameID fast paths (encoded_atom = atom + 1; 0 = uncached/fallback) */
uint32_t ibex_jsi_atom_from_ascii(
    IbexJsiRuntime* rt,
    const char* data,
    size_t len,
    uint32_t* out_atom,
    IbexJsiError* err);
uint32_t ibex_jsi_atom_from_utf8(
    IbexJsiRuntime* rt,
    const uint8_t* data,
    size_t len,
    uint32_t* out_atom,
    IbexJsiError* err);
uint32_t ibex_jsi_atom_from_utf16(
    IbexJsiRuntime* rt,
    const uint16_t* data,
    size_t len,
    uint32_t* out_atom,
    IbexJsiError* err);
uint32_t ibex_jsi_handle_to_atom(IbexJsiRuntime* rt, IbexJsiHandle handle);
IbexJsiHandle ibex_jsi_atom_to_handle(IbexJsiRuntime* rt, uint32_t encoded_atom);
IbexJsiBytes ibex_jsi_atom_utf8(IbexJsiRuntime* rt, uint32_t encoded_atom);
bool ibex_jsi_atom_utf8_view(
    IbexJsiRuntime* rt,
    uint32_t encoded_atom,
    const uint8_t** out_ptr,
    size_t* out_len);
IbexJsiUtf16 ibex_jsi_atom_utf16(IbexJsiRuntime* rt, uint32_t encoded_atom);
void ibex_jsi_atom_get_data(
    IbexJsiRuntime* rt,
    uint32_t encoded_atom,
    void* ctx,
    IbexJsiStringDataCb cb);

IbexJsiBytes ibex_jsi_symbol_to_string(IbexJsiRuntime* rt, IbexJsiHandle sym);

uint32_t ibex_jsi_bigint_from_i64(
    IbexJsiRuntime* rt,
    int64_t val,
    IbexJsiHandle* out,
    IbexJsiError* err);
uint32_t ibex_jsi_bigint_from_u64(
    IbexJsiRuntime* rt,
    uint64_t val,
    IbexJsiHandle* out,
    IbexJsiError* err);
bool ibex_jsi_bigint_is_i64(IbexJsiRuntime* rt, IbexJsiHandle bi);
bool ibex_jsi_bigint_is_u64(IbexJsiRuntime* rt, IbexJsiHandle bi);
uint64_t ibex_jsi_bigint_truncate(IbexJsiRuntime* rt, IbexJsiHandle bi);
uint32_t ibex_jsi_bigint_to_string(
    IbexJsiRuntime* rt,
    IbexJsiHandle bi,
    int32_t radix,
    IbexJsiHandle* out,
    IbexJsiError* err);

uint32_t ibex_jsi_value_from_json_utf8(
    IbexJsiRuntime* rt,
    const uint8_t* json,
    size_t len,
    IbexJsiValue* out,
    IbexJsiError* err);

/* Objects, prototypes, properties, predicates, equality */
uint32_t ibex_jsi_object_create(
    IbexJsiRuntime* rt,
    IbexJsiHandle* out,
    IbexJsiError* err);
uint32_t ibex_jsi_object_create_with_proto(
    IbexJsiRuntime* rt,
    IbexJsiValue proto,
    IbexJsiHandle* out,
    IbexJsiError* err);
uint32_t ibex_jsi_object_set_proto(
    IbexJsiRuntime* rt,
    IbexJsiHandle obj,
    IbexJsiValue proto,
    IbexJsiError* err);
uint32_t ibex_jsi_object_get_proto(
    IbexJsiRuntime* rt,
    IbexJsiHandle obj,
    IbexJsiValue* out,
    IbexJsiError* err);

uint32_t ibex_jsi_object_get_prop(
    IbexJsiRuntime* rt,
    IbexJsiHandle obj,
    IbexJsiHandle key,
    IbexJsiValue* out,
    IbexJsiError* err);
uint32_t ibex_jsi_object_get_prop_val(
    IbexJsiRuntime* rt,
    IbexJsiHandle obj,
    IbexJsiValue key,
    IbexJsiValue* out,
    IbexJsiError* err);
uint32_t ibex_jsi_object_has_prop(
    IbexJsiRuntime* rt,
    IbexJsiHandle obj,
    IbexJsiHandle key,
    bool* out,
    IbexJsiError* err);
uint32_t ibex_jsi_object_has_prop_val(
    IbexJsiRuntime* rt,
    IbexJsiHandle obj,
    IbexJsiValue key,
    bool* out,
    IbexJsiError* err);
uint32_t ibex_jsi_object_set_prop(
    IbexJsiRuntime* rt,
    IbexJsiHandle obj,
    IbexJsiHandle key,
    IbexJsiValue val,
    IbexJsiError* err);
uint32_t ibex_jsi_object_set_prop_val(
    IbexJsiRuntime* rt,
    IbexJsiHandle obj,
    IbexJsiValue key,
    IbexJsiValue val,
    IbexJsiError* err);
uint32_t ibex_jsi_object_delete_prop(
    IbexJsiRuntime* rt,
    IbexJsiHandle obj,
    IbexJsiHandle key,
    IbexJsiError* err);
uint32_t ibex_jsi_object_delete_prop_val(
    IbexJsiRuntime* rt,
    IbexJsiHandle obj,
    IbexJsiValue key,
    IbexJsiError* err);
uint32_t ibex_jsi_object_get_prop_atom(
    IbexJsiRuntime* rt,
    IbexJsiHandle obj,
    uint32_t encoded_atom,
    IbexJsiValue* out,
    IbexJsiError* err);
uint32_t ibex_jsi_object_has_prop_atom(
    IbexJsiRuntime* rt,
    IbexJsiHandle obj,
    uint32_t encoded_atom,
    bool* out,
    IbexJsiError* err);
uint32_t ibex_jsi_object_set_prop_atom(
    IbexJsiRuntime* rt,
    IbexJsiHandle obj,
    uint32_t encoded_atom,
    IbexJsiValue val,
    IbexJsiError* err);
uint32_t ibex_jsi_object_delete_prop_atom(
    IbexJsiRuntime* rt,
    IbexJsiHandle obj,
    uint32_t encoded_atom,
    IbexJsiError* err);
uint32_t ibex_jsi_object_get_property_names(
    IbexJsiRuntime* rt,
    IbexJsiHandle obj,
    IbexJsiHandle* out,
    IbexJsiError* err);

bool ibex_jsi_object_is_array(const IbexJsiRuntime* rt, IbexJsiHandle obj);
bool ibex_jsi_object_is_array_buffer(const IbexJsiRuntime* rt, IbexJsiHandle obj);
bool ibex_jsi_object_is_typed_array(const IbexJsiRuntime* rt, IbexJsiHandle obj);
bool ibex_jsi_object_is_uint8_array(const IbexJsiRuntime* rt, IbexJsiHandle obj);
bool ibex_jsi_object_is_function(const IbexJsiRuntime* rt, IbexJsiHandle obj);
bool ibex_jsi_strict_equals(
    const IbexJsiRuntime* rt,
    IbexJsiHandle a,
    IbexJsiHandle b);
uint32_t ibex_jsi_instance_of(
    IbexJsiRuntime* rt,
    IbexJsiHandle obj,
    IbexJsiHandle ctor,
    bool* out,
    IbexJsiError* err);
void ibex_jsi_set_external_memory_pressure(
    IbexJsiRuntime* rt,
    IbexJsiHandle obj,
    size_t amount);

/* WeakObject & NativeState */
uint32_t ibex_jsi_weak_create(
    IbexJsiRuntime* rt,
    IbexJsiHandle obj,
    IbexJsiHandle* out,
    IbexJsiError* err);
IbexJsiValue ibex_jsi_weak_lock(IbexJsiRuntime* rt, IbexJsiHandle weak);
bool ibex_jsi_native_state_has(const IbexJsiRuntime* rt, IbexJsiHandle obj);
void* ibex_jsi_native_state_get(const IbexJsiRuntime* rt, IbexJsiHandle obj);
uint32_t ibex_jsi_native_state_set(
    IbexJsiRuntime* rt,
    IbexJsiHandle obj,
    void* state_ptr,
    IbexJsiDestroyFn destroy_fn,
    IbexJsiError* err);

/* Arrays, ArrayBuffers, TypedArrays */
uint32_t ibex_jsi_array_create(
    IbexJsiRuntime* rt,
    size_t len,
    IbexJsiHandle* out,
    IbexJsiError* err);
uint32_t ibex_jsi_array_size(
    IbexJsiRuntime* rt,
    IbexJsiHandle arr,
    size_t* out,
    IbexJsiError* err);
uint32_t ibex_jsi_array_get(
    IbexJsiRuntime* rt,
    IbexJsiHandle arr,
    size_t idx,
    IbexJsiValue* out,
    IbexJsiError* err);
uint32_t ibex_jsi_array_set(
    IbexJsiRuntime* rt,
    IbexJsiHandle arr,
    size_t idx,
    IbexJsiValue val,
    IbexJsiError* err);
uint32_t ibex_jsi_array_push(
    IbexJsiRuntime* rt,
    IbexJsiHandle arr,
    const IbexJsiValue* elems,
    size_t count,
    size_t* out_len,
    IbexJsiError* err);

uint32_t ibex_jsi_array_buffer_create_mutable(
    IbexJsiRuntime* rt,
    uint8_t* data,
    size_t size,
    void* owner_ptr,
    IbexJsiDestroyFn destroy_fn,
    IbexJsiHandle* out,
    IbexJsiError* err);
size_t ibex_jsi_array_buffer_size(const IbexJsiRuntime* rt, IbexJsiHandle ab);
uint8_t* ibex_jsi_array_buffer_data(const IbexJsiRuntime* rt, IbexJsiHandle ab);
bool ibex_jsi_array_buffer_detached(const IbexJsiRuntime* rt, IbexJsiHandle ab);
void* ibex_jsi_array_buffer_get_mutable_owner(
    const IbexJsiRuntime* rt,
    IbexJsiHandle ab);

uint32_t ibex_jsi_typed_array_buffer(
    IbexJsiRuntime* rt,
    IbexJsiHandle ta,
    IbexJsiHandle* out,
    IbexJsiError* err);
size_t ibex_jsi_typed_array_byte_offset(const IbexJsiRuntime* rt, IbexJsiHandle ta);
size_t ibex_jsi_typed_array_byte_length(const IbexJsiRuntime* rt, IbexJsiHandle ta);
size_t ibex_jsi_typed_array_length(const IbexJsiRuntime* rt, IbexJsiHandle ta);
uint32_t ibex_jsi_uint8_array_create(
    IbexJsiRuntime* rt,
    size_t len,
    IbexJsiHandle* out,
    IbexJsiError* err);
uint32_t ibex_jsi_uint8_array_create_from_buffer(
    IbexJsiRuntime* rt,
    IbexJsiHandle ab,
    size_t offset,
    size_t len,
    IbexJsiHandle* out,
    IbexJsiError* err);

/* Functions, HostFunction, HostObject, Errors */
uint32_t ibex_jsi_host_function_create(
    IbexJsiRuntime* rt,
    IbexJsiHandle name_prop,
    uint32_t param_count,
    void* user_data,
    IbexJsiHostFnCall call_fn,
    IbexJsiDestroyFn destroy_fn,
    IbexJsiHandle* out,
    IbexJsiError* err);
uint32_t ibex_jsi_host_function_create_atom(
    IbexJsiRuntime* rt,
    uint32_t encoded_atom,
    uint32_t param_count,
    void* user_data,
    IbexJsiHostFnCall call_fn,
    IbexJsiDestroyFn destroy_fn,
    IbexJsiHandle* out,
    IbexJsiError* err);
bool ibex_jsi_function_is_host(const IbexJsiRuntime* rt, IbexJsiHandle func);
void* ibex_jsi_function_get_host_data(
    const IbexJsiRuntime* rt,
    IbexJsiHandle func);
uint32_t ibex_jsi_function_call(
    IbexJsiRuntime* rt,
    IbexJsiHandle func,
    IbexJsiValue this_val,
    const IbexJsiValue* args,
    size_t count,
    IbexJsiValue* out,
    IbexJsiError* err);
uint32_t ibex_jsi_function_call_ctor(
    IbexJsiRuntime* rt,
    IbexJsiHandle func,
    const IbexJsiValue* args,
    size_t count,
    IbexJsiValue* out,
    IbexJsiError* err);

uint32_t ibex_jsi_host_object_create(
    IbexJsiRuntime* rt,
    void* user_data,
    IbexJsiHostObjGetFn get_fn,
    IbexJsiHostObjSetFn set_fn,
    IbexJsiHostObjKeysFn keys_fn,
    IbexJsiDestroyFn destroy_fn,
    IbexJsiHandle* out,
    IbexJsiError* err);
bool ibex_jsi_object_is_host(const IbexJsiRuntime* rt, IbexJsiHandle obj);
void* ibex_jsi_object_get_host_data(
    const IbexJsiRuntime* rt,
    IbexJsiHandle obj);

uint32_t ibex_jsi_create_error(
    IbexJsiRuntime* rt,
    uint32_t error_kind,
    IbexJsiHandle msg_str,
    IbexJsiValue* out,
    IbexJsiError* err);

/* Fast-path direct-view & raw-Value FFI entry points */
const IbexJsiFastView* ibex_jsi_runtime_fast_view(const IbexJsiRuntime* rt);
uint32_t ibex_jsi_register_root_slab(
    IbexJsiRuntime* rt,
    uint64_t* base,
    size_t count,
    size_t stride);
uint32_t ibex_jsi_register_cb_slab(
    IbexJsiRuntime* rt,
    uint64_t* base,
    size_t count,
    size_t stride);
void ibex_jsi_clear_root_slabs(IbexJsiRuntime* rt);
uint64_t ibex_jsi_take_handle_raw(IbexJsiRuntime* rt, IbexJsiHandle handle);
size_t ibex_jsi_alloc_root_slots(
    IbexJsiRuntime* rt,
    IbexJsiHandle* out_handles,
    size_t count);
uint32_t ibex_jsi_fast_object_create(
    IbexJsiRuntime* rt,
    uint64_t* out_raw,
    IbexJsiError* err);
uint32_t ibex_jsi_fast_object_create_with_proto(
    IbexJsiRuntime* rt,
    uint64_t proto_raw,
    uint64_t* out_raw,
    IbexJsiError* err);
uint32_t ibex_jsi_fast_bigint_from_i64(
    IbexJsiRuntime* rt,
    int64_t val,
    uint64_t* out_raw,
    IbexJsiError* err);
uint32_t ibex_jsi_fast_bigint_from_u64(
    IbexJsiRuntime* rt,
    uint64_t val,
    uint64_t* out_raw,
    IbexJsiError* err);
uint32_t ibex_jsi_fast_string_from_ascii(
    IbexJsiRuntime* rt,
    const char* data,
    size_t len,
    uint64_t* out_raw,
    IbexJsiError* err);
uint32_t ibex_jsi_fast_string_from_utf8(
    IbexJsiRuntime* rt,
    const uint8_t* data,
    size_t len,
    uint64_t* out_raw,
    IbexJsiError* err);
uint32_t ibex_jsi_fast_string_from_utf16(
    IbexJsiRuntime* rt,
    const uint16_t* data,
    size_t len,
    uint64_t* out_raw,
    IbexJsiError* err);
uint32_t ibex_jsi_fast_array_create(
    IbexJsiRuntime* rt,
    size_t len,
    uint64_t* out_raw,
    IbexJsiError* err);
uint32_t ibex_jsi_fast_array_push_raw(
    IbexJsiRuntime* rt,
    uint64_t arr_raw,
    const uint64_t* elems_raw,
    size_t count,
    size_t* out_len,
    IbexJsiError* err);
uint32_t ibex_jsi_fast_array_set_raw(
    IbexJsiRuntime* rt,
    uint64_t arr_raw,
    size_t idx,
    uint64_t val_raw,
    IbexJsiError* err);
uint32_t ibex_jsi_fast_array_get_raw(
    IbexJsiRuntime* rt,
    uint64_t arr_raw,
    size_t idx,
    uint64_t* out_raw,
    IbexJsiError* err);
uint32_t ibex_jsi_fast_get_prop_atom_raw(
    IbexJsiRuntime* rt,
    uint64_t obj_raw,
    uint32_t encoded_atom,
    uint64_t* out_raw,
    uint32_t* out_ic_shape,
    uint32_t* out_ic_slot,
    IbexJsiError* err);
uint32_t ibex_jsi_fast_set_prop_atom_raw(
    IbexJsiRuntime* rt,
    uint64_t obj_raw,
    uint32_t encoded_atom,
    uint64_t val_raw,
    uint32_t* out_ic_shape,
    uint32_t* out_ic_slot,
    uint32_t* out_add_from,
    uint32_t* out_add_to,
    uint32_t* out_add_slot,
    uint32_t* out_add_epoch,
    IbexJsiError* err);
uint32_t ibex_jsi_fast_array_proto_clean_epoch(const IbexJsiRuntime* rt);
bool ibex_jsi_fast_empty_for_in_info(
    const IbexJsiRuntime* rt,
    uint32_t* out_epoch,
    uint32_t* out_map_proto,
    uint32_t* out_set_proto);
uint32_t ibex_jsi_fast_array_buffer_create_mutable_raw(
    IbexJsiRuntime* rt,
    uint8_t* data,
    size_t size,
    void* owner_ptr,
    IbexJsiDestroyFn destroy_fn,
    uint64_t* out_raw,
    IbexJsiError* err);
uint32_t ibex_jsi_fast_host_function_create_atom_raw(
    IbexJsiRuntime* rt,
    uint32_t encoded_atom,
    uint32_t param_count,
    void* user_data,
    IbexJsiHostFnCall call_fn,
    IbexJsiDestroyFn destroy_fn,
    uint64_t* out_raw,
    IbexJsiError* err);
bool ibex_jsi_fast_promise_then_slot(
    IbexJsiRuntime* rt,
    uint32_t* out_epoch,
    uint32_t* out_slot);
uint32_t ibex_jsi_fast_has_prop_atom_raw(
    IbexJsiRuntime* rt,
    uint64_t obj_raw,
    uint32_t encoded_atom,
    bool* out,
    uint32_t* out_ic_shape,
    uint32_t* out_ic_slot,
    uint32_t* out_miss_shape,
    uint32_t* out_miss_epoch,
    IbexJsiError* err);
uint32_t ibex_jsi_fast_get_prop_val_raw(
    IbexJsiRuntime* rt,
    uint64_t obj_raw,
    uint64_t key_raw,
    uint64_t* out_raw,
    IbexJsiError* err);
uint32_t ibex_jsi_fast_set_prop_val_raw(
    IbexJsiRuntime* rt,
    uint64_t obj_raw,
    uint64_t key_raw,
    uint64_t val_raw,
    IbexJsiError* err);
uint32_t ibex_jsi_fast_function_call_raw(
    IbexJsiRuntime* rt,
    uint64_t func_raw,
    uint64_t this_raw,
    const uint64_t* args_raw,
    size_t count,
    uint64_t* out_raw,
    IbexJsiError* err);
uint32_t ibex_jsi_fast_function_call_raw3(
    IbexJsiRuntime* rt,
    uint64_t func_raw,
    uint64_t this_raw,
    uint64_t a0,
    uint64_t a1,
    uint64_t a2,
    size_t count,
    uint64_t* out_raw,
    IbexJsiError* err);
uint32_t ibex_jsi_fast_create_error_raw(
    IbexJsiRuntime* rt,
    uint32_t error_kind,
    uint64_t msg_raw,
    uint64_t* out_raw,
    IbexJsiError* err);
uint32_t ibex_jsi_fast_function_call_ctor_raw(
    IbexJsiRuntime* rt,
    uint64_t func_raw,
    const uint64_t* args_raw,
    size_t count,
    uint64_t* out_raw,
    IbexJsiError* err);
uint32_t ibex_jsi_fast_uint8_array_create(
    IbexJsiRuntime* rt,
    size_t len,
    uint64_t* out_raw,
    IbexJsiError* err);
uint32_t ibex_jsi_fast_uint8_array_create_from_buffer_raw(
    IbexJsiRuntime* rt,
    uint64_t ab_raw,
    size_t offset,
    size_t len,
    uint64_t* out_raw,
    IbexJsiError* err);
bool ibex_jsi_fast_native_state_lookup_raw(
    const IbexJsiRuntime* rt,
    uint64_t obj_raw,
    void** out_ptr,
    uint32_t* out_cache_shape,
    uint32_t* out_cache_slot);
uint32_t ibex_jsi_fast_instance_of_raw(
    IbexJsiRuntime* rt,
    uint64_t obj_raw,
    uint64_t ctor_raw,
    bool* out,
    uint32_t* out_rprops_off,
    uint32_t* out_rprops_shape,
    uint32_t* out_proto_slot,
    uint32_t* out_epoch,
    IbexJsiError* err);
bool ibex_jsi_fast_native_state_has_raw(
    const IbexJsiRuntime* rt,
    uint64_t obj_raw);
void* ibex_jsi_fast_native_state_get_raw(
    const IbexJsiRuntime* rt,
    uint64_t obj_raw);

typedef uint64_t (*IbexJsiFastExtCallFn)(
    void* ctx,
    void* vm_state,
    uint32_t bound_cap,
    uint64_t this_raw,
    const uint64_t* args,
    uint32_t argc,
    int32_t* out_status);
uint32_t ibex_jsi_set_fast_ext_call(
    IbexJsiRuntime* rt,
    IbexJsiFastExtCallFn fn_ptr,
    void* ctx);
void ibex_jsi_record_fast_ext_js_error(
    IbexJsiRuntime* rt,
    IbexJsiValue js_err);
void ibex_jsi_record_fast_ext_native_error(
    IbexJsiRuntime* rt,
    const char* msg,
    size_t len);
bool ibex_jsi_finish_fast_ext_slow(IbexJsiRuntime* rt);

#ifdef __cplusplus
}
#endif

#endif /* IBEX_JSI_H */
