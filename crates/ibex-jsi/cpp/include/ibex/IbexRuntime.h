#pragma once

#ifdef __cplusplus

#include <jsi/jsi.h>
#include <cstddef>
#include <memory>

namespace facebook::ibex {

struct IbexRuntimeConfig {
  /// Maximum heap size in bytes. Pass 0 to use Ibex's default heap limit.
  size_t maxHeapBytes = 0;
};

/// Create a new React Native JSI Runtime backed by the Ibex JS/TS VM.
std::unique_ptr<facebook::jsi::Runtime> makeIbexRuntime(
    const IbexRuntimeConfig& config = {});

} // namespace facebook::ibex

#endif // __cplusplus
