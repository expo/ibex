#include "IbexCollator.h"

#include <CoreFoundation/CoreFoundation.h>

#include <memory>
#include <string>
#include <type_traits>

namespace facebook::ibex {

namespace {

struct Release {
  void operator()(CFTypeRef ref) const noexcept {
    CFRelease(ref);
  }
};

template <typename T>
using CFOwned = std::unique_ptr<std::remove_pointer_t<T>, Release>;

using Sensitivity = IbexCollatorOptions::Sensitivity;
using CaseFirst = IbexCollatorOptions::CaseFirst;

/// U+FFFE has the lowest weight of all characters. U+0300 after it is only an accent.
constexpr std::u16string_view kLowest = u"\uFFFE";
constexpr std::u16string_view kLowestWithAccent = u"\uFFFE\u0300";

std::u16string withoutPunctuation(std::u16string_view text) {
  static const auto punctuation = CFCharacterSetGetPredefined(kCFCharacterSetPunctuation);
  static const auto space = CFCharacterSetGetPredefined(kCFCharacterSetWhitespaceAndNewline);
  std::u16string kept;
  kept.reserve(text.size());
  for (const char16_t unit : text) {
    if (!CFCharacterSetIsCharacterMember(punctuation, unit) &&
        !CFCharacterSetIsCharacterMember(space, unit)) {
      kept.push_back(unit);
    }
  }
  return kept;
}

/// CoreFoundation is correct only if all differences count. Its options to ignore the case or the
/// accents also ignore the letters of a language: `ñ` is equal to `n` in Spanish.
class AppleCollator final : public IbexCollator {
 public:
  AppleCollator(CFOwned<CFLocaleRef> locale, const IbexCollatorOptions& options)
      : locale_(std::move(locale)),
        // `é` is equal to `e` and U+0301 only with `kCFCompareNonliteral`.
        flags_(
            kCFCompareLocalized | kCFCompareNonliteral |
            (options.numeric ? kCFCompareNumerically : 0)),
        sensitivity_(options.sensitivity),
        ignorePunctuation_(options.ignorePunctuation) {}

  int compare(std::u16string_view left, std::u16string_view right) noexcept override {
    if (ignorePunctuation_) {
      return compareLevel(withoutPunctuation(left), withoutPunctuation(right));
    }
    return compareLevel(left, right);
  }

 private:
  int compareLevel(std::u16string_view left, std::u16string_view right) const {
    if (sensitivity_ == Sensitivity::Variant) {
      return compareAll(left, right, 0);
    }
    const int letters = compareWith({}, kLowest, left, right);
    if (letters != 0 || sensitivity_ == Sensitivity::Base) {
      return letters;
    }
    return sensitivity_ == Sensitivity::Accent
        ? compareWith(kLowest, kLowestWithAccent, left, right)
        : compareAll(left, right, kCFCompareDiacriticInsensitive);
  }

  /// Compares only the differences that are at least as important as the one between the two endings.
  /// Without such a difference, the string with the higher ending is always the greater one.
  int compareWith(
      std::u16string_view lower,
      std::u16string_view higher,
      std::u16string_view left,
      std::u16string_view right) const {
    const auto join = [](std::u16string_view text, std::u16string_view ending) {
      return std::u16string(text).append(ending);
    };
    if (compareAll(join(left, lower), join(right, higher), 0) > 0) {
      return 1;
    }
    return compareAll(join(left, higher), join(right, lower), 0) < 0 ? -1 : 0;
  }

  int compareAll(
      std::u16string_view left,
      std::u16string_view right,
      CFStringCompareFlags flags) const {
    const auto view = [](std::u16string_view text) {
      return CFOwned<CFStringRef>(CFStringCreateWithCharactersNoCopy(
          nullptr,
          reinterpret_cast<const UniChar*>(text.data()),
          static_cast<CFIndex>(text.size()),
          kCFAllocatorNull));
    };
    const auto a = view(left);
    const auto b = view(right);
    if (!a || !b) {
      return left.compare(right);
    }
    const auto range = CFRangeMake(0, CFStringGetLength(a.get()));
    return static_cast<int>(CFStringCompareWithOptionsAndLocale(
        a.get(), b.get(), range, flags_ | flags, locale_.get()));
  }

  CFOwned<CFLocaleRef> locale_;
  CFStringCompareFlags flags_;
  Sensitivity sensitivity_;
  bool ignorePunctuation_;
};

} // namespace

std::unique_ptr<IbexCollator> createAppleCollator(const IbexCollatorOptions& options) noexcept {
  std::string tag = options.locale;
  tag += tag.find("-u-") == std::string::npos ? "-u-kf-" : "-kf-";
  switch (options.caseFirst) {
    case CaseFirst::Upper:
      tag += "upper";
      break;
    case CaseFirst::Lower:
      tag += "lower";
      break;
    case CaseFirst::False:
      // Danish has uppercase letters first by default.
      tag += "false";
      break;
  }
  const CFOwned<CFStringRef> name(
      CFStringCreateWithCString(nullptr, tag.c_str(), kCFStringEncodingUTF8));
  CFOwned<CFLocaleRef> locale(name ? CFLocaleCreate(nullptr, name.get()) : nullptr);
  if (!locale) {
    return nullptr;
  }
  return std::make_unique<AppleCollator>(std::move(locale), options);
}

} // namespace facebook::ibex
