#include "JIbexInstance.h"

#include "AndroidCollator.h"
#include "ibex/IbexRuntime.h"
#include "ibex_jsi.h"

#include <android/asset_manager.h>
#include <android/asset_manager_jni.h>
#include <android/log.h>
#include <cxxreact/MessageQueueThread.h>
#include <unistd.h>

#include <cstdint>
#include <cstring>
#include <exception>
#include <limits>
#include <new>
#include <string>

namespace facebook::react {

namespace {

class IbexJSRuntimeHolder final : public JSIRuntimeHolder {
 public:
  explicit IbexJSRuntimeHolder(std::unique_ptr<jsi::Runtime> runtime)
      : JSIRuntimeHolder(std::move(runtime)) {}

  void unstable_initializeOnJsThread() override {
    facebook::ibex::bindIbexRuntimeToCurrentThread(getRuntime());
  }
};

struct JLocale : public jni::JavaClass<JLocale> {
  static constexpr auto kJavaDescriptor = "Ljava/util/Locale;";
};

struct JLocaleCategory : public jni::JavaClass<JLocaleCategory> {
  static constexpr auto kJavaDescriptor = "Ljava/util/Locale$Category;";
};

/// Hermes uses this locale too. Java changes it when the user selects another language.
size_t currentLocale(char* out, size_t capacity) noexcept {
  try {
    static const auto locale = JLocale::javaClassStatic();
    static const auto getDefault =
        locale->getStaticMethod<JLocale::javaobject(JLocaleCategory::javaobject)>("getDefault");
    // Never deleted: if `exit` deletes it on a thread without JNI, fbjni aborts the process.
    static const auto format = [] {
      auto category = JLocaleCategory::javaClassStatic();
      const auto field = category->getStaticField<JLocaleCategory::javaobject>("FORMAT");
      return jni::make_global(category->getStaticFieldValue(field)).release();
    }();
    static const auto toLanguageTag = locale->getMethod<jstring()>("toLanguageTag");
    const std::string tag = toLanguageTag(getDefault(locale, format))->toStdString();
    if (tag.size() <= capacity) {
      std::memcpy(out, tag.data(), tag.size());
    }
    return tag.size();
  } catch (const std::exception& e) {
    __android_log_print(ANDROID_LOG_WARN, "IbexInstance", "Failed to read the locale: %s", e.what());
    return 0;
  }
}

struct AssetDropCtx {
  AAsset* asset;
  JavaVM* jvm;
  jobject assetManagerGlobalRef;
};

void closeAssetDrop(void* rawCtx) noexcept {
  if (rawCtx == nullptr) {
    return;
  }
  auto* ctx = static_cast<AssetDropCtx*>(rawCtx);
  if (ctx->asset != nullptr) {
    AAsset_close(ctx->asset);
  }
  if (ctx->jvm != nullptr && ctx->assetManagerGlobalRef != nullptr) {
    JNIEnv* env = nullptr;
    const jint status = ctx->jvm->GetEnv(reinterpret_cast<void**>(&env), JNI_VERSION_1_6);
    if (status == JNI_OK && env != nullptr) {
      env->DeleteGlobalRef(ctx->assetManagerGlobalRef);
    } else if (status == JNI_EDETACHED) {
      if (ctx->jvm->AttachCurrentThread(&env, nullptr) == JNI_OK && env != nullptr) {
        env->DeleteGlobalRef(ctx->assetManagerGlobalRef);
        ctx->jvm->DetachCurrentThread();
      }
    }
  }
  delete ctx;
}

} // namespace

jni::local_ref<JIbexInstance::jhybriddata> JIbexInstance::initHybrid(
    jni::alias_ref<jclass> /*unused*/,
    jlong maxHeapBytes) {
  size_t limit = 0;
  if (maxHeapBytes > 0) {
    const uint64_t u = static_cast<uint64_t>(maxHeapBytes);
    const uint64_t maxSize = static_cast<uint64_t>(std::numeric_limits<size_t>::max());
    limit = static_cast<size_t>(u > maxSize ? maxSize : u);
  }
  return makeCxxInstance(limit);
}

bool JIbexInstance::prewarmFile(
    jni::alias_ref<jclass> /*unused*/,
    jni::alias_ref<jstring> filePath) {
  if (!filePath) {
    return false;
  }
  const std::string path = filePath->toStdString();
  if (path.empty()) {
    return false;
  }
  return ibex_jsi_prewarm_file(path.data(), path.size());
}

bool JIbexInstance::prewarmAsset(
    jni::alias_ref<jclass> /*unused*/,
    jni::alias_ref<JIbexAssetManager::javaobject> assetManager,
    jni::alias_ref<jstring> assetName) {
  if (!assetManager || !assetName) {
    return false;
  }
  std::string name = assetName->toStdString();
  constexpr char kAssetsPrefix[] = "assets://";
  constexpr size_t kAssetsPrefixLen = sizeof(kAssetsPrefix) - 1;
  if (name.compare(0, kAssetsPrefixLen, kAssetsPrefix) == 0) {
    name.erase(0, kAssetsPrefixLen);
  }
  if (name.empty()) {
    return false;
  }

  JNIEnv* env = jni::Environment::current();
  if (env == nullptr) {
    return false;
  }
  JavaVM* jvm = nullptr;
  if (env->GetJavaVM(&jvm) != JNI_OK || jvm == nullptr) {
    return false;
  }

  // Android NDK requires holding a VM reference to the Java AssetManager while any
  // native AAssetManager / AAsset derived from it remains alive.
  jobject globalAssetMgr = env->NewGlobalRef(assetManager.get());
  if (globalAssetMgr == nullptr) {
    return false;
  }

  AAssetManager* mgr = AAssetManager_fromJava(env, globalAssetMgr);
  if (mgr == nullptr) {
    env->DeleteGlobalRef(globalAssetMgr);
    return false;
  }

  AAsset* asset = AAssetManager_open(mgr, name.c_str(), AASSET_MODE_BUFFER);
  if (asset == nullptr) {
    env->DeleteGlobalRef(globalAssetMgr);
    return false;
  }

  // Only prewarm uncompressed APK assets so we never inflate a multi-MB bundle synchronously on
  // the calling thread (typically Application.onCreate on the main thread).
  off64_t fdStart = 0;
  off64_t fdLength = 0;
  const int assetFd = AAsset_openFileDescriptor64(asset, &fdStart, &fdLength);
  if (assetFd < 0) {
    __android_log_print(
        ANDROID_LOG_WARN,
        "IbexInstance",
        "Skipping prewarm for compressed asset '%s'; add its extension to androidResources.noCompress for zero-copy prewarming",
        name.c_str());
    AAsset_close(asset);
    env->DeleteGlobalRef(globalAssetMgr);
    return false;
  }
  close(assetFd);

  const void* data = AAsset_getBuffer(asset);
  const off64_t len64 = AAsset_getLength64(asset);
  if (data == nullptr || len64 < 4 ||
      static_cast<uint64_t>(len64) > static_cast<uint64_t>(std::numeric_limits<size_t>::max())) {
    AAsset_close(asset);
    env->DeleteGlobalRef(globalAssetMgr);
    return false;
  }
  if (AAsset_isAllocated(asset) != 0) {
    __android_log_print(
        ANDROID_LOG_WARN,
        "IbexInstance",
        "Asset '%s' was copied into heap memory instead of mapped zero-copy",
        name.c_str());
  }

  auto* ctx = new (std::nothrow) AssetDropCtx{asset, jvm, globalAssetMgr};
  if (ctx == nullptr) {
    AAsset_close(asset);
    env->DeleteGlobalRef(globalAssetMgr);
    return false;
  }

  return ibex_jsi_prewarm_buffer(
      static_cast<const uint8_t*>(data),
      static_cast<size_t>(len64),
      &closeAssetDrop,
      ctx);
}

void JIbexInstance::clearPrewarmCache(jni::alias_ref<jclass> /*unused*/) {
  ibex_jsi_clear_prewarm_cache();
}

void JIbexInstance::registerNatives() {
  registerHybrid({
      makeNativeMethod("initHybrid", JIbexInstance::initHybrid),
      makeNativeMethod("prewarmFile", JIbexInstance::prewarmFile),
      makeNativeMethod("prewarmAsset", JIbexInstance::prewarmAsset),
      makeNativeMethod("clearPrewarmCache", JIbexInstance::clearPrewarmCache),
  });
}

std::unique_ptr<JSRuntime> JIbexInstance::createJSRuntime(
    std::shared_ptr<MessageQueueThread> /*msgQueueThread*/) noexcept {
  try {
    facebook::ibex::IbexRuntimeConfig cfg;
    cfg.maxHeapBytes = maxHeapBytes_;
    cfg.bindToCreatingThread = false;
    cfg.locale = currentLocale;
    cfg.createCollator = facebook::ibex::createAndroidCollator;
    auto runtime = facebook::ibex::makeIbexRuntime(cfg);
    auto errorProto = runtime->global()
                          .getPropertyAsObject(*runtime, "Error")
                          .getPropertyAsObject(*runtime, "prototype");
    errorProto.setProperty(*runtime, "jsEngine", "ibex");
    return std::make_unique<IbexJSRuntimeHolder>(std::move(runtime));
  } catch (const std::exception& e) {
    __android_log_print(
        ANDROID_LOG_ERROR,
        "IbexInstance",
        "Failed to create Ibex JSRuntime: %s",
        e.what());
    return nullptr;
  } catch (...) {
    __android_log_print(
        ANDROID_LOG_ERROR,
        "IbexInstance",
        "Failed to create Ibex JSRuntime: unknown C++ exception");
    return nullptr;
  }
}

} // namespace facebook::react
