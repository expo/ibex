#pragma once

#include "ibex/IbexRuntime.h"

namespace facebook::ibex {

/// Creates a collator that uses `android.icu.text`, for `IbexRuntimeConfig::createCollator`.
std::unique_ptr<IbexCollator> createAndroidCollator(const IbexCollatorOptions& options) noexcept;

} // namespace facebook::ibex
