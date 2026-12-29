#include "AndroidCollator.h"

#include <android/log.h>
#include <fbjni/fbjni.h>

#include <exception>
#include <utility>

namespace facebook::ibex {

namespace {

struct JULocale : public jni::JavaClass<JULocale> {
  static constexpr auto kJavaDescriptor = "Landroid/icu/util/ULocale;";
};

struct JCollator : public jni::JavaClass<JCollator> {
  static constexpr auto kJavaDescriptor = "Landroid/icu/text/Collator;";
};

struct JRuleBasedCollator : public jni::JavaClass<JRuleBasedCollator, JCollator> {
  static constexpr auto kJavaDescriptor = "Landroid/icu/text/RuleBasedCollator;";
};

jni::local_ref<jstring> makeString(std::u16string_view text) {
  auto* env = jni::Environment::current();
  auto string = jni::adopt_local(
      env->NewString(reinterpret_cast<const jchar*>(text.data()), static_cast<jsize>(text.size())));
  FACEBOOK_JNI_THROW_PENDING_EXCEPTION();
  return string;
}

class AndroidCollator final : public IbexCollator {
 public:
  explicit AndroidCollator(jni::alias_ref<JRuleBasedCollator::javaobject> collator)
      : collator_(jni::make_global(collator)) {}

  ~AndroidCollator() override {
    // Java does not always know the thread that deletes the runtime.
    const jni::ThreadScope scope;
    collator_.reset();
  }

  int compare(std::u16string_view left, std::u16string_view right) noexcept override {
    try {
      static const auto compare =
          JRuleBasedCollator::javaClassStatic()->getMethod<jint(jstring, jstring)>("compare");
      return compare(collator_, makeString(left).get(), makeString(right).get());
    } catch (const std::exception&) {
      return left.compare(right);
    }
  }

 private:
  jni::global_ref<JRuleBasedCollator::javaobject> collator_;
};

} // namespace

std::unique_ptr<IbexCollator> createAndroidCollator(const IbexCollatorOptions& options) noexcept {
  using Sensitivity = IbexCollatorOptions::Sensitivity;
  using CaseFirst = IbexCollatorOptions::CaseFirst;
  // The constants of `android.icu.text.Collator`.
  constexpr jint kPrimary = 0;
  constexpr jint kSecondary = 1;
  constexpr jint kTertiary = 2;
  constexpr jint kCanonicalDecomposition = 17;
  try {
    const auto locales = JULocale::javaClassStatic();
    const auto collators = JCollator::javaClassStatic();
    const auto type = JRuleBasedCollator::javaClassStatic();
    const auto locale = locales->getStaticMethod<JULocale::javaobject(jstring)>("forLanguageTag")(
        locales, jni::make_jstring(options.locale).get());
    // Each call returns a new object.
    const auto instance =
        collators->getStaticMethod<JCollator::javaobject(JULocale::javaobject)>("getInstance")(
            collators, locale.get());
    const auto collator = jni::dynamic_ref_cast<JRuleBasedCollator::javaobject>(instance);

    const auto setInt = [&](const char* name, jint value) {
      type->getMethod<void(jint)>(name)(collator, value);
    };
    const auto setBool = [&](const char* name, bool value) {
      type->getMethod<void(jboolean)>(name)(collator, static_cast<jboolean>(value));
    };
    // `é` is equal to `e` and U+0301.
    setInt("setDecomposition", kCanonicalDecomposition);
    switch (options.sensitivity) {
      case Sensitivity::Base:
      case Sensitivity::Case:
        setInt("setStrength", kPrimary);
        break;
      case Sensitivity::Accent:
        setInt("setStrength", kSecondary);
        break;
      case Sensitivity::Variant:
        setInt("setStrength", kTertiary);
        break;
    }
    setBool("setCaseLevel", options.sensitivity == Sensitivity::Case);
    setBool("setNumericCollation", options.numeric);
    setBool("setAlternateHandlingShifted", options.ignorePunctuation);
    // Danish has uppercase letters first by default.
    setBool("setUpperCaseFirst", options.caseFirst == CaseFirst::Upper);
    if (options.caseFirst == CaseFirst::Lower) {
      setBool("setLowerCaseFirst", true);
    }
    return std::make_unique<AndroidCollator>(collator);
  } catch (const std::exception& e) {
    __android_log_print(
        ANDROID_LOG_WARN, "IbexInstance", "Failed to create a collator: %s", e.what());
    return nullptr;
  }
}

} // namespace facebook::ibex
