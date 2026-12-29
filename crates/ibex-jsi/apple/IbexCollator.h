#pragma once

#include "ibex/IbexRuntime.h"

namespace facebook::ibex {

/// Creates a collator that uses CoreFoundation, for `IbexRuntimeConfig::createCollator`.
std::unique_ptr<IbexCollator> createAppleCollator(const IbexCollatorOptions& options) noexcept;

} // namespace facebook::ibex
