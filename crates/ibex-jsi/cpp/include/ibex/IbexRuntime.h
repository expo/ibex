#pragma once

#ifdef __cplusplus

#include <jsi/jsi.h>
#include <cstddef>
#include <memory>
#include <string>
#include <string_view>

namespace facebook::ibex {

/// How a collator compares two strings. The values are the same as in `Intl.Collator`.
struct IbexCollatorOptions {
  enum class Sensitivity { Base, Accent, Case, Variant };
  enum class CaseFirst { False, Upper, Lower };

  /// A BCP 47 tag. It can select a special order: `de-u-co-phonebk`, or `de-u-co-search` for a search.
  std::string locale;
  Sensitivity sensitivity = Sensitivity::Variant;
  CaseFirst caseFirst = CaseFirst::False;
  bool numeric = false;
  bool ignorePunctuation = false;
};

class IbexCollator {
 public:
  virtual ~IbexCollator() = default;

  /// Returns a negative number, 0 or a positive number.
  virtual int compare(std::u16string_view left, std::u16string_view right) noexcept = 0;
};

struct IbexRuntimeConfig {
  /// Maximum heap size in bytes. Pass 0 to use Ibex's default heap limit.
  size_t maxHeapBytes = 0;

  /// When true, immediately binds the lock-free handle pool to the creating thread.
  /// Leave false (the default) when constructing the runtime on a factory thread and executing
  /// JS on a different thread (call `bindIbexRuntimeToCurrentThread` once on the JS thread) or
  /// when running JS on a serial queue whose underlying OS thread may vary between blocks.
  bool bindToCreatingThread = false;

  /// Writes the locale of the user to `out`, without a NUL, and returns its length, or 0 if there is
  /// none. The locale is a BCP 47 tag or an `NSLocale` identifier. It is ignored if it is longer than
  /// `capacity`. `Intl` calls the function each time a script needs the default locale, on the thread
  /// that runs the script. The function must not throw, and must not use the runtime. Without it the
  /// default locale is `en-US`. The React Native factories for Apple platforms and Android set it.
  size_t (*locale)(char* out, size_t capacity) = nullptr;

  /// Creates a collator for `Intl.Collator` and `localeCompare`, or returns null if the platform has
  /// none for these options. The runtime calls the function and its collators on the thread that runs
  /// the script, and deletes the collators at the latest with itself. They must not throw, and must
  /// not use the runtime. Without the function there is no `Intl.Collator`, and `localeCompare`
  /// compares the UTF-16 units. The React Native factories for Apple platforms and Android set it. A
  /// library with the ICU4X data (`--collator-data`) never calls it.
  std::unique_ptr<IbexCollator> (*createCollator)(const IbexCollatorOptions& options) = nullptr;
};

/// Create a new React Native JSI Runtime backed by the Ibex JS/TS VM.
std::unique_ptr<facebook::jsi::Runtime> makeIbexRuntime(
    const IbexRuntimeConfig& config = {});

/// Permanently bind an unbound `IbexRuntime`'s lock-free handle pool to the calling JS thread.
/// Must be called at most once, on the dedicated JS thread. Serialized JS calls on another thread
/// while the bound JS thread is blocked (such as React Native's synchronous main-thread
/// `RuntimeScheduler::executeNowOnTheSameThread`) remain safe: they allocate shared nodes and
/// leave queued owner-node drops for the bound JS thread to drain when it resumes. Runtime
/// teardown must run on the bound JS thread (or after handle drops on that thread have stopped).
/// Safe no-op if already bound or not an `IbexRuntime`.
void bindIbexRuntimeToCurrentThread(facebook::jsi::Runtime& runtime) noexcept;

} // namespace facebook::ibex

#endif // __cplusplus
