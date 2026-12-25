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
/// `bundleURL.path`). Safe no-op for null or non-bytecode paths.
void jsrt_prewarm_ibex_bundle_path(const char* file_path);

#ifdef __cplusplus
}
#endif
