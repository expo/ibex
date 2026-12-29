#include "IbexCollator.h"

#include <CoreFoundation/CoreFoundation.h>

#include <algorithm>
#include <memory>
#include <string>
#include <string_view>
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

/// U+FFFE has the lowest weight of all characters. U+0300 after it is only an accent. The order for
/// `base` is not consistent if the text itself has U+FFFE, which is not a character.
constexpr std::u16string_view kLowest = u"\uFFFE";
constexpr std::u16string_view kLowestWithAccent = u"\uFFFE\u0300";

/// The characters that `ignorePunctuation` ignores.
CFOwned<CFCharacterSetRef> createPunctuation(std::string_view locale) {
  CFOwned<CFMutableCharacterSetRef> set(CFCharacterSetCreateMutableCopy(
      nullptr, CFCharacterSetGetPredefined(kCFCharacterSetPunctuation)));
  CFCharacterSetUnion(set.get(), CFCharacterSetGetPredefined(kCFCharacterSetWhitespaceAndNewline));
  if (locale == "th" || locale.starts_with("th-")) {
    // Thai also ignores the marks for an abbreviation and for a repeated word.
    CFCharacterSetAddCharactersInString(set.get(), CFSTR("\u0E2F\u0E46"));
  }
  return CFOwned<CFCharacterSetRef>(CFCharacterSetCreateCopy(nullptr, set.get()));
}

/// Replaces the punctuation with a character that ICU ignores, because it must still end a number:
/// `1.10` is not 110.
std::u16string withoutPunctuation(std::u16string_view text, CFCharacterSetRef punctuation) {
  std::u16string result(text);
  for (size_t i = 0, length = 1; i < result.size(); i += length) {
    const bool pair = i + 1 < result.size() && CFStringIsSurrogateHighCharacter(result[i]) &&
        CFStringIsSurrogateLowCharacter(result[i + 1]);
    length = pair ? 2 : 1;
    const UTF32Char character =
        pair ? CFStringGetLongCharacterForSurrogatePair(result[i], result[i + 1]) : result[i];
    if (CFCharacterSetIsLongCharacterMember(punctuation, character)) {
      result.replace(i, length, length, u'\u0001');
    }
  }
  return result;
}

/// A surrogate can be a part of a mark.
bool canBeMark(char16_t unit) {
  static const auto marks = CFCharacterSetGetPredefined(kCFCharacterSetNonBase);
  return unit >= 0x300 &&
      (CFCharacterSetIsCharacterMember(marks, unit) || CFStringIsSurrogateHighCharacter(unit) ||
       CFStringIsSurrogateLowCharacter(unit));
}

/// Without a mark, the text cannot have marks in a wrong order.
bool hasMarks(std::u16string_view text) {
  return std::any_of(text.begin(), text.end(), canBeMark);
}

/// Puts the marks of each letter in the canonical order. CoreFoundation does not ask ICU to do it.
/// `CFStringNormalize` needs quadratic time if the text gets longer, so it gets short pieces. No
/// piece ends before a mark.
std::u16string decomposed(std::u16string_view text) {
  std::u16string result;
  while (!text.empty()) {
    size_t size = std::min<size_t>(text.size(), 256);
    while (size < text.size() && canBeMark(text[size])) {
      ++size;
    }
    const CFOwned<CFMutableStringRef> piece(CFStringCreateMutable(nullptr, 0));
    CFStringAppendCharacters(
        piece.get(), reinterpret_cast<const UniChar*>(text.data()), static_cast<CFIndex>(size));
    CFStringNormalize(piece.get(), kCFStringNormalizationFormD);
    const CFIndex length = CFStringGetLength(piece.get());
    const size_t start = result.size();
    result.resize(start + static_cast<size_t>(length));
    CFStringGetCharacters(
        piece.get(), CFRangeMake(0, length), reinterpret_cast<UniChar*>(result.data() + start));
    text.remove_prefix(size);
  }
  return result;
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
        punctuation_(options.ignorePunctuation ? createPunctuation(options.locale) : nullptr) {}

  int compare(std::u16string_view left, std::u16string_view right) noexcept override {
    std::u16string leftText;
    std::u16string rightText;
    return compareLevel(prepare(left, leftText), prepare(right, rightText));
  }

 private:
  /// Returns `text`, or the changed text in `storage`.
  std::u16string_view prepare(std::u16string_view text, std::u16string& storage) const {
    if (punctuation_) {
      text = storage = withoutPunctuation(text, punctuation_.get());
    }
    if (hasMarks(text)) {
      text = storage = decomposed(text);
    }
    return text;
  }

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
    if (compareAll(left, right, 0, lower, higher) > 0) {
      return 1;
    }
    return compareAll(left, right, 0, higher, lower) < 0 ? -1 : 0;
  }

  /// CoreFoundation skips a common prefix, also if it ends inside a letter, and gives ICU only the
  /// rest. The first characters added here are different, so ICU gets the whole strings. It ignores
  /// these characters.
  int compareAll(
      std::u16string_view left,
      std::u16string_view right,
      CFStringCompareFlags flags,
      std::u16string_view leftEnding = {},
      std::u16string_view rightEnding = {}) const {
    const auto join = [](char16_t first, std::u16string_view text, std::u16string_view ending) {
      std::u16string joined;
      joined.reserve(1 + text.size() + ending.size());
      return joined.append(1, first).append(text).append(ending);
    };
    const auto leftText = join(u'\u0001', left, leftEnding);
    const auto rightText = join(u'\u0002', right, rightEnding);
    const auto view = [](std::u16string_view text) {
      return CFOwned<CFStringRef>(CFStringCreateWithCharactersNoCopy(
          nullptr,
          reinterpret_cast<const UniChar*>(text.data()),
          static_cast<CFIndex>(text.size()),
          kCFAllocatorNull));
    };
    const auto a = view(leftText);
    const auto b = view(rightText);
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
  CFOwned<CFCharacterSetRef> punctuation_;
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
