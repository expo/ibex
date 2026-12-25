#import "IbexRuntimeFactory.h"

#include "ibex/IbexRuntime.h"

#include <cxxreact/MessageQueueThread.h>
#include <jsi/jsi.h>
#include <react/runtime/JSRuntimeFactory.h>

#include <memory>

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

class RCTIbexInstance final : public JSRuntimeFactory {
 public:
  explicit RCTIbexInstance(size_t maxHeapBytes) : maxHeapBytes_(maxHeapBytes) {}

  std::unique_ptr<JSRuntime> createJSRuntime(
      std::shared_ptr<MessageQueueThread> /*msgQueueThread*/) noexcept override {
    try {
      facebook::ibex::IbexRuntimeConfig cfg;
      cfg.maxHeapBytes = maxHeapBytes_;
      cfg.bindToCreatingThread = false;
      auto runtime = facebook::ibex::makeIbexRuntime(cfg);
      auto errorProto = runtime->global()
                            .getPropertyAsObject(*runtime, "Error")
                            .getPropertyAsObject(*runtime, "prototype");
      errorProto.setProperty(*runtime, "jsEngine", "ibex");
      return std::make_unique<IbexJSRuntimeHolder>(std::move(runtime));
    } catch (...) {
      return nullptr;
    }
  }

 private:
  size_t maxHeapBytes_;
};

} // namespace

} // namespace facebook::react

extern "C" {

JSRuntimeFactoryRef jsrt_create_ibex_factory(void) {
  return jsrt_create_ibex_factory_with_heap_limit(0);
}

JSRuntimeFactoryRef jsrt_create_ibex_factory_with_heap_limit(size_t max_heap_bytes) {
  return reinterpret_cast<JSRuntimeFactoryRef>(
      new facebook::react::RCTIbexInstance(max_heap_bytes));
}

} // extern "C"
