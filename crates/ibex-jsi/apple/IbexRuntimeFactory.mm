#import "IbexRuntimeFactory.h"

#include "ibex/IbexRuntime.h"

#include <cxxreact/MessageQueueThread.h>
#include <jsi/jsi.h>
#include <react/runtime/JSRuntimeFactory.h>

#include <memory>

namespace facebook::react {

namespace {

class RCTIbexInstance final : public JSRuntimeFactory {
 public:
  explicit RCTIbexInstance(size_t maxHeapBytes) : maxHeapBytes_(maxHeapBytes) {}

  std::unique_ptr<JSRuntime> createJSRuntime(
      std::shared_ptr<MessageQueueThread> /*msgQueueThread*/) noexcept override {
    try {
      facebook::ibex::IbexRuntimeConfig cfg;
      cfg.maxHeapBytes = maxHeapBytes_;
      auto runtime = facebook::ibex::makeIbexRuntime(cfg);
      // Keep the setup handles scoped so zero external handles remain on the factory thread when
      // returning; HandlePool then rebinds lazily to jsMessageThread on the first JS-thread call.
      {
        auto errorProto = runtime->global()
                              .getPropertyAsObject(*runtime, "Error")
                              .getPropertyAsObject(*runtime, "prototype");
        errorProto.setProperty(*runtime, "jsEngine", "ibex");
      }
      return std::make_unique<JSIRuntimeHolder>(std::move(runtime));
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
