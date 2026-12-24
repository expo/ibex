#pragma once

#ifdef __cplusplus

#include <jsi/jsi.h>
#include <cstddef>
#include <memory>

namespace facebook::ibex {

struct IbexRuntimeConfig {
  /// Maximum heap size in bytes. Pass 0 to use Ibex's default heap limit.
  size_t maxHeapBytes = 0;

  /// When true, immediately binds the lock-free handle pool to the creating thread.
  /// Leave false (the default) when constructing the runtime on a factory thread and executing
  /// JS on a different thread (call `bindIbexRuntimeToCurrentThread` once on the JS thread) or
  /// when running JS on a serial queue whose underlying OS thread may vary between blocks.
  bool bindToCreatingThread = false;
};

/// Create a new React Native JSI Runtime backed by the Ibex JS/TS VM.
std::unique_ptr<facebook::jsi::Runtime> makeIbexRuntime(
    const IbexRuntimeConfig& config = {});

/// Permanently bind an unbound `IbexRuntime`'s lock-free handle pool to the calling JS thread.
/// Must be called at most once, on the dedicated thread that serializes JS execution, GC, and
/// runtime teardown (or after stopping handle drops on that thread before destroying `runtime`
/// elsewhere). Safe no-op if already bound or not an `IbexRuntime`.
void bindIbexRuntimeToCurrentThread(facebook::jsi::Runtime& runtime) noexcept;

} // namespace facebook::ibex

#endif // __cplusplus
