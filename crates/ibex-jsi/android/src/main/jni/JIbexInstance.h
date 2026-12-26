#pragma once

#include <fbjni/fbjni.h>
#include <jni.h>
#include <jsi/jsi.h>

#if __has_include(<React/runtime/JSRuntimeFactory.h>)
#include <React/runtime/JSRuntimeFactory.h>
#elif __has_include(<react/runtime/JSRuntimeFactory.h>)
#include <react/runtime/JSRuntimeFactory.h>
#else
#error "React Native JSRuntimeFactory.h not found in include paths"
#endif

#if __has_include(<react/runtime/jni/JJSRuntimeFactory.h>)
#include <react/runtime/jni/JJSRuntimeFactory.h>
#else
namespace facebook::react {

// Matches ReactAndroid's header-only JJSRuntimeFactory ABI so JReactInstance::cthis()
// casts HybridData to JSRuntimeFactory identically to JHermesInstance.
class JJSRuntimeFactory : public jni::HybridClass<JJSRuntimeFactory>, public JSRuntimeFactory {
 public:
  static auto constexpr kJavaDescriptor = "Lcom/facebook/react/runtime/JSRuntimeFactory;";

 private:
  friend HybridBase;
};

} // namespace facebook::react
#endif

#include <cstddef>
#include <memory>

namespace facebook::react {

struct JIbexAssetManager : public jni::JavaClass<JIbexAssetManager> {
  static constexpr auto kJavaDescriptor = "Landroid/content/res/AssetManager;";
};

class JIbexInstance : public jni::HybridClass<JIbexInstance, JJSRuntimeFactory> {
 public:
  static constexpr auto kJavaDescriptor = "Ldev/expo/ibex/jsi/IbexInstance;";

  static jni::local_ref<jhybriddata> initHybrid(
      jni::alias_ref<jclass> /*unused*/,
      jlong maxHeapBytes);

  static bool prewarmFile(
      jni::alias_ref<jclass> /*unused*/,
      jni::alias_ref<jstring> filePath);

  static bool prewarmAsset(
      jni::alias_ref<jclass> /*unused*/,
      jni::alias_ref<JIbexAssetManager::javaobject> assetManager,
      jni::alias_ref<jstring> assetName);

  static void clearPrewarmCache(jni::alias_ref<jclass> /*unused*/);

  static void registerNatives();

  explicit JIbexInstance(size_t maxHeapBytes) : maxHeapBytes_(maxHeapBytes) {}

  std::unique_ptr<JSRuntime> createJSRuntime(
      std::shared_ptr<MessageQueueThread> msgQueueThread) noexcept override;

 private:
  friend HybridBase;

  size_t maxHeapBytes_;
};

} // namespace facebook::react
