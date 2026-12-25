#pragma once

#include <stddef.h>

typedef void* JSRuntimeFactoryRef;

#ifdef __cplusplus
extern "C" {
#endif

/// Creates a React Native 0.89+ JSRuntimeFactory backed by Ibex.
/// Return this from `createJSRuntimeFactory()` in your `RCTDefaultReactNativeFactoryDelegate`
/// or `ExpoReactNativeFactoryDelegate` subclass.
JSRuntimeFactoryRef jsrt_create_ibex_factory(void);

/// Same as `jsrt_create_ibex_factory()`, with an explicit heap cap in bytes (0 = default).
JSRuntimeFactoryRef jsrt_create_ibex_factory_with_heap_limit(size_t max_heap_bytes);

/// Starts asynchronous read-only mmap and parallel bytecode verification of a local immutable
/// `.ibc` or `IBXB` bundle file on background threads (for example, call from
/// `application(_:didFinishLaunchingWithOptions:)` or `createJSRuntimeFactory()` with
/// `bundleURL.path`). Idempotent for the same unchanged file; safe no-op for null or non-bytecode
/// paths. The file must remain immutable from this call while the job stays cached (until evicted
/// or cleared and any active workers finish exiting) and through the lifetime of any runtime or
/// prepared script that uses it.
void jsrt_prewarm_ibex_bundle_path(const char* file_path);

/// Evicts any cached bundle prewarm started by `jsrt_prewarm_ibex_bundle_path` and signals
/// asynchronous cancellation (returns before active background workers finish exiting).
void jsrt_clear_ibex_prewarm_cache(void);

#ifdef __cplusplus
}
#endif
