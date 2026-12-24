// Standalone C++ regression tests for the Ibex JSI adapter (HandlePool, FastView, PackedDouble NaN).
// Build against React Native JSI headers and libibex_jsi.a:
//   clang++ -std=c++20 -Wall -Wextra -Werror -O2 \
//     -Icrates/ibex-jsi/cpp/include -Icrates/ibex-jsi/cpp -Icrates/ibex-jsi/include \
//     -I<rn>/ReactCommon/jsi \
//     crates/ibex-jsi/tests/cpp_adapter_tests.cpp \
//     crates/ibex-jsi/cpp/IbexRuntime.cpp crates/ibex-jsi/cpp/IbexRuntimeObjects.cpp \
//     <rn>/ReactCommon/jsi/jsi/jsi.cpp target/debug/libibex_jsi.a \
//     -framework CoreFoundation -framework Security -o /tmp/ibex_cpp_tests && /tmp/ibex_cpp_tests

#include "ibex/IbexRuntime.h"
#include "IbexRuntimeInternal.h"

#include <jsi/jsi.h>

#include <atomic>
#include <cassert>
#include <cmath>
#include <cstdint>
#include <cstdio>
#include <cstring>
#include <memory>
#include <string>
#include <thread>
#include <vector>

using namespace facebook;

namespace {

jsi::Value evalJs(jsi::Runtime& rt, const char* src) {
  return rt.evaluateJavaScript(std::make_shared<jsi::StringBuffer>(src), "test.js");
}

double makeForgedNan(uint64_t bits) {
  double d = 0.0;
  std::memcpy(&d, &bits, sizeof(d));
  return d;
}

void testNonCanonicalNanPackedDoubleArray() {
  auto rt = ibex::makeIbexRuntime();
  const double forged = makeForgedNan(0xfffe000000000008ULL);

  // Create a PackedDouble array and overwrite + push in-place + push causing growth.
  evalJs(*rt, "globalThis.__arr = [1.5, 2.5];");
  auto arr = rt->global().getPropertyAsObject(*rt, "__arr").asArray(*rt);
  arr.setValueAtIndex(*rt, 0, jsi::Value(forged));

  // Push once (in-place or grow) and 16 more times to exercise both in-place and grow loops.
  arr.push(*rt, jsi::Value(forged));
  for (int i = 0; i < 16; ++i) {
    arr.push(*rt, jsi::Value(forged), jsi::Value(static_cast<double>(i)));
  }

  auto ok = evalJs(
      *rt,
      "(() => {"
      "  const a = globalThis.__arr;"
      "  if (a.length !== 35) return 'bad-len:' + a.length;"
      "  const mapped = a.map(x => typeof x + ':' + Number.isNaN(x));"
      "  if (mapped[0] !== 'number:true') return 'bad-0:' + mapped[0];"
      "  if (mapped[1] !== 'number:false') return 'bad-1:' + mapped[1];"
      "  if (mapped[2] !== 'number:true') return 'bad-2:' + mapped[2];"
      "  for (let i = 0; i < 16; i++) {"
      "    if (mapped[3 + i * 2] !== 'number:true') return 'bad-push:' + i + ':' + mapped[3 + i * 2];"
      "    if (mapped[4 + i * 2] !== 'number:false') return 'bad-num:' + i + ':' + mapped[4 + i * 2];"
      "  }"
      "  const sorted = a.slice().sort();"
      "  for (let i = 0; i < sorted.length; i++) {"
      "    if (typeof sorted[i] !== 'number') return 'bad-sort:' + i + ':' + typeof sorted[i];"
      "  }"
      "  return 'ok';"
      "})()");
  assert(ok.isString());
  assert(ok.asString(*rt).utf8(*rt) == "ok");
  std::printf("[pass] testNonCanonicalNanPackedDoubleArray\n");
}

void testCrossThreadFactoryCreationAndRebind() {
  // Case 1: Created on thread A with zero JSI calls, then executed on thread B.
  {
    auto rt = ibex::makeIbexRuntime();
    std::thread jsThread([rt = std::move(rt)]() mutable {
      auto* impl = static_cast<ibex::detail::IbexRuntime*>(rt.get());
      for (int i = 0; i < 512; ++i) {
        auto obj = jsi::Object(*rt);
        obj.setProperty(*rt, "k", i);
      }
      assert(impl->isHandlePoolBoundToCurrentThread());
      auto v = evalJs(*rt, "1 + 2");
      assert(v.asNumber() == 3.0);
      rt.reset();
    });
    jsThread.join();
  }

  // Case 2: Mirror RCTIbexInstance::createJSRuntime: construct and set Error.prototype.jsEngine
  // on thread A (dropping transient handles before returning), then run JS on thread B.
  {
    auto rt = ibex::makeIbexRuntime();
    {
      auto errorProto = rt->global()
                            .getPropertyAsObject(*rt, "Error")
                            .getPropertyAsObject(*rt, "prototype");
      errorProto.setProperty(*rt, "jsEngine", "ibex");
    }
    std::thread jsThread([rt = std::move(rt)]() mutable {
      auto* impl = static_cast<ibex::detail::IbexRuntime*>(rt.get());
      auto eng = evalJs(*rt, "Error.prototype.jsEngine");
      assert(eng.isString() && eng.asString(*rt).utf8(*rt) == "ibex");
      assert(impl->isHandlePoolBoundToCurrentThread());
      for (int i = 0; i < 1024; ++i) {
        auto obj = jsi::Object(*rt);
        obj.setProperty(*rt, "n", i);
      }
      assert(impl->isHandlePoolBoundToCurrentThread());
      rt->instrumentation().collectGarbage("");
      rt.reset();
    });
    jsThread.join();
  }
  std::printf("[pass] testCrossThreadFactoryCreationAndRebind\n");
}

struct TrackingNativeState final : public jsi::NativeState {
  std::atomic<int>* destroyed;
  explicit TrackingNativeState(std::atomic<int>* d) : destroyed(d) {}
  ~TrackingNativeState() override {
    destroyed->fetch_add(1, std::memory_order_seq_cst);
  }
};

void testOffThreadHandleDropsDuringGcAndDrainMicrotasks() {
  // Keep one handle on thread A while thread B uses the runtime so shared nodes are also tested,
  // and drop handles from a third thread concurrently with GC on thread B.
  auto rt = ibex::makeIbexRuntime();
  auto pinnedOnThreadA = std::make_unique<jsi::Object>(*rt);

  std::atomic<int> stateDestroyed{0};

  std::thread jsThread([&rt, &stateDestroyed]() {
    // 1. Concurrent off-thread handle destruction during repeated GC collections.
    for (int round = 0; round < 10; ++round) {
      std::vector<jsi::Value> toDropOffThread;
      toDropOffThread.reserve(128);
      for (int i = 0; i < 128; ++i) {
        auto obj = jsi::Object(*rt);
        obj.setProperty(*rt, "idx", i);
        toDropOffThread.emplace_back(std::move(obj));
      }
      std::thread dropper([handles = std::move(toDropOffThread)]() mutable {
        handles.clear();
      });
      for (int g = 0; g < 8; ++g) {
        evalJs(*rt, "({ a: [1, 2, 3], b: 'alloc_' + Math.random() })");
        rt->instrumentation().collectGarbage("");
      }
      dropper.join();
      rt->drainMicrotasks();
    }

    // 2. drainMicrotasks() drains remoteDrops_ even when zero microtasks are pending.
    {
      auto obj = jsi::Object(*rt);
      obj.setNativeState(*rt, std::make_shared<TrackingNativeState>(&stateDestroyed));
      std::thread dropper([o = std::move(obj)]() mutable {
        (void)o;
      });
      dropper.join();
      // No microtasks pending: drainMicrotasks must still flush remoteDrops_.
      assert(rt->drainMicrotasks());
      rt->instrumentation().collectGarbage("");
      assert(stateDestroyed.load(std::memory_order_seq_cst) == 1);
    }

    // 3. Destroy runtime while pinnedOnThreadA still exists on thread A.
    rt.reset();
  });

  jsThread.join();
  // Drop handle after ~IbexRuntime() completes: must cleanly free HandlePool without UAF.
  pinnedOnThreadA.reset();
  std::printf("[pass] testOffThreadHandleDropsDuringGcAndDrainMicrotasks\n");
}

} // namespace

int main() {
  testNonCanonicalNanPackedDoubleArray();
  testCrossThreadFactoryCreationAndRebind();
  testOffThreadHandleDropsDuringGcAndDrainMicrotasks();
  std::printf("ALL C++ ADAPTER TESTS PASSED\n");
  return 0;
}
