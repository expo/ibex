// Standalone C++ regression tests for the Ibex JSI adapter (HandlePool, FastView, PackedDouble NaN).
// Run via: ./crates/ibex-jsi/scripts/test-cpp.sh

#include "ibex/IbexRuntime.h"
#include "IbexRuntimeInternal.h"

#ifdef __APPLE__
#include "IbexCollator.h"
#endif

#include <jsi/jsi.h>

#include <atomic>
#include <cassert>
#include <chrono>
#include <cmath>
#include <condition_variable>
#include <cstdint>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <memory>
#include <mutex>
#include <pthread.h>
#include <string>
#include <string_view>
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

struct TrackingNativeState final : public jsi::NativeState {
  std::atomic<int>* destroyed;
  explicit TrackingNativeState(std::atomic<int>* d) : destroyed(d) {}
  ~TrackingNativeState() override {
    destroyed->fetch_add(1, std::memory_order_seq_cst);
  }
};

void testNonCanonicalNanPackedDoubleArray() {
  ibex::IbexRuntimeConfig cfg;
  cfg.bindToCreatingThread = true;
  auto rt = ibex::makeIbexRuntime(cfg);
  auto* impl = static_cast<ibex::detail::IbexRuntime*>(rt.get());
  assert(impl->isHandlePoolBoundToCurrentThread());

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

void testCrossThreadFactoryCreationAndExplicitBind() {
  // Mirror RCTIbexInstance::createJSRuntime + JSRuntime::unstable_initializeOnJsThread:
  // default bindToCreatingThread = false keeps HandlePool unbound on factory thread A,
  // even after JSI calls, and explicit bindIbexRuntimeToCurrentThread permanently binds
  // to JS thread B.
  auto rt = ibex::makeIbexRuntime();
  auto* impl = static_cast<ibex::detail::IbexRuntime*>(rt.get());
  assert(!impl->isHandlePoolBoundToCurrentThread());
  {
    auto errorProto = rt->global()
                          .getPropertyAsObject(*rt, "Error")
                          .getPropertyAsObject(*rt, "prototype");
    errorProto.setProperty(*rt, "jsEngine", "ibex");
  }
  assert(!impl->isHandlePoolBoundToCurrentThread());

  std::thread jsThread([rt = std::move(rt)]() mutable {
    auto* rtImpl = static_cast<ibex::detail::IbexRuntime*>(rt.get());
    assert(!rtImpl->isHandlePoolBoundToCurrentThread());
    ibex::bindIbexRuntimeToCurrentThread(*rt);
    assert(rtImpl->isHandlePoolBoundToCurrentThread());
    // Pre-bind factory drops were drained during bind.
    assert(rtImpl->handlePoolRemoteDropCount() == 0);

    // Calling bind from another thread after binding must be a safe no-op.
    std::thread other([&rt]() {
      ibex::bindIbexRuntimeToCurrentThread(*rt);
    });
    other.join();
    assert(rtImpl->isHandlePoolBoundToCurrentThread());

    auto eng = evalJs(*rt, "Error.prototype.jsEngine");
    assert(eng.isString() && eng.asString(*rt).utf8(*rt) == "ibex");
    for (int i = 0; i < 1024; ++i) {
      auto obj = jsi::Object(*rt);
      obj.setProperty(*rt, "n", i);
    }
    assert(rtImpl->handlePoolSlabCount() == 1);
    rt->instrumentation().collectGarbage("");
    rt.reset();
  });
  jsThread.join();
  std::printf("[pass] testCrossThreadFactoryCreationAndExplicitBind\n");
}

void testFactoryHandleDroppedConcurrentlyWithJsAndGc() {
  // Thread A creates the runtime (default unbound) and keeps live handles attached to
  // TrackingNativeState. Thread B binds as the JS thread and runs JS + GC while Thread A
  // drops its handles concurrently with GC on Thread B. Also tests creating a handle on A,
  // moving it to B, and dropping it on B (must drain cleanly with zero leaks).
  std::atomic<int> stateDestroyed{0};
  auto rt = ibex::makeIbexRuntime();

  constexpr int kThreadACount = 64;
  std::vector<jsi::Object> heldOnThreadA;
  heldOnThreadA.reserve(kThreadACount);
  for (int i = 0; i < kThreadACount; ++i) {
    auto obj = jsi::Object(*rt);
    obj.setNativeState(*rt, std::make_shared<TrackingNativeState>(&stateDestroyed));
    heldOnThreadA.push_back(std::move(obj));
  }

  // Handle created on A, moved to B, and dropped on B.
  auto movedToThreadB = jsi::Object(*rt);
  movedToThreadB.setNativeState(*rt, std::make_shared<TrackingNativeState>(&stateDestroyed));

  std::atomic<bool> jsThreadBound{false};
  std::atomic<bool> threadADropped{false};

  std::thread jsThread([&rt,
                        &stateDestroyed,
                        &jsThreadBound,
                        &threadADropped,
                        moved = std::move(movedToThreadB)]() mutable {
    auto* rtImpl = static_cast<ibex::detail::IbexRuntime*>(rt.get());
    ibex::bindIbexRuntimeToCurrentThread(*rt);
    assert(rtImpl->isHandlePoolBoundToCurrentThread());

    // Drop the handle created on A while running on B; must reclaim cleanly.
    {
      auto local = std::move(moved);
      (void)local;
    }

    // Signal Thread A to drop its handles concurrently with JS execution and GC.
    jsThreadBound.store(true, std::memory_order_release);

    for (int i = 0; i < 64; ++i) {
      evalJs(*rt, "({ a: [1, 2, 3], b: 'alloc_' + Math.random() })");
      rt->instrumentation().collectGarbage("");
      rt->drainMicrotasks();
    }

    while (!threadADropped.load(std::memory_order_acquire)) {
      std::this_thread::yield();
    }

    // Drain remote drops and run GC: all kThreadACount + 1 NativeStates must be reclaimed.
    assert(rt->drainMicrotasks());
    assert(rtImpl->handlePoolRemoteDropCount() == 0);
    rt->instrumentation().collectGarbage("");
    assert(stateDestroyed.load(std::memory_order_seq_cst) == kThreadACount + 1);
    rt.reset();
  });

  while (!jsThreadBound.load(std::memory_order_acquire)) {
    std::this_thread::yield();
  }
  // Drop Thread A's handles one by one concurrently with JS + GC on Thread B.
  while (!heldOnThreadA.empty()) {
    heldOnThreadA.pop_back();
  }
  threadADropped.store(true, std::memory_order_release);

  jsThread.join();
  std::printf("[pass] testFactoryHandleDroppedConcurrentlyWithJsAndGc\n");
}

void testSerialQueueUnboundMultiThreadNoLeaks() {
  // Valid jsi.h setup: serial dispatch queue where each serialized block may execute on a
  // different OS thread. With bindToCreatingThread = false and no bind call, every handle is
  // a shared node and drains cleanly across arbitrary threads with bounded slab count.
  std::atomic<int> stateDestroyed{0};
  auto rt = ibex::makeIbexRuntime();
  auto* impl = static_cast<ibex::detail::IbexRuntime*>(rt.get());
  assert(!impl->isHandlePoolBoundToCurrentThread());

  constexpr int kRounds = 24;
  constexpr int kPerRound = 32;
  for (int r = 0; r < kRounds; ++r) {
    std::vector<jsi::Object> batch;
    std::thread producer([&rt, &batch, &stateDestroyed]() {
      batch.reserve(kPerRound);
      for (int i = 0; i < kPerRound; ++i) {
        auto obj = jsi::Object(*rt);
        obj.setProperty(*rt, "v", i);
        obj.setNativeState(*rt, std::make_shared<TrackingNativeState>(&stateDestroyed));
        batch.push_back(std::move(obj));
      }
    });
    producer.join();

    // Drop on a different OS thread.
    std::thread consumer([handles = std::move(batch)]() mutable {
      handles.clear();
    });
    consumer.join();

    // Drain and collect on yet another OS thread.
    std::thread collector([&rt]() {
      auto* rtImpl = static_cast<ibex::detail::IbexRuntime*>(rt.get());
      assert(!rtImpl->isHandlePoolBoundToCurrentThread());
      assert(rt->drainMicrotasks());
      assert(rtImpl->handlePoolRemoteDropCount() == 0);
      rt->instrumentation().collectGarbage("");
    });
    collector.join();
  }

  assert(stateDestroyed.load(std::memory_order_seq_cst) == kRounds * kPerRound);
  // 24 * 32 = 768 handles created and dropped across 72 threads must reuse the single 256-node slab.
  assert(impl->handlePoolSlabCount() == 1);
  rt.reset();
  std::printf("[pass] testSerialQueueUnboundMultiThreadNoLeaks\n");
}

void testOffThreadHandleDropsDuringGcDrainAndTeardown() {
  std::atomic<int> stateDestroyed{0};
  std::unique_ptr<jsi::Object> outlivingHandle;

  std::thread jsThread([&stateDestroyed, &outlivingHandle]() {
    ibex::IbexRuntimeConfig cfg;
    cfg.bindToCreatingThread = true;
    auto rt = ibex::makeIbexRuntime(cfg);
    auto* rtImpl = static_cast<ibex::detail::IbexRuntime*>(rt.get());
    assert(rtImpl->isHandlePoolBoundToCurrentThread());

    // 1. Concurrent off-thread destruction of bound owner nodes during repeated GC collections.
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
    assert(rtImpl->handlePoolRemoteDropCount() == 0);
    assert(rtImpl->handlePoolSlabCount() == 1);

    // 2. drainMicrotasks() flushes remoteDrops_ even when zero microtasks are pending.
    {
      auto obj = jsi::Object(*rt);
      obj.setNativeState(*rt, std::make_shared<TrackingNativeState>(&stateDestroyed));
      std::thread dropper([o = std::move(obj)]() mutable {
        (void)o;
      });
      dropper.join();
      assert(rt->drainMicrotasks());
      rt->instrumentation().collectGarbage("");
      assert(stateDestroyed.load(std::memory_order_seq_cst) == 1);
    }

    // 3. Hand an owner handle to the main thread and destroy runtime before main drops it.
    outlivingHandle = std::make_unique<jsi::Object>(*rt);
    rt.reset();
  });

  jsThread.join();
  // Drop handle after ~IbexRuntime() completes: must cleanly free HandlePool without UAF.
  outlivingHandle.reset();
  std::printf("[pass] testOffThreadHandleDropsDuringGcDrainAndTeardown\n");
}

void testSynchronousJsOnNonOwnerThreadPreservesOwnerHandles() {
  // Mirror React Native iOS RuntimeScheduler::executeNowOnTheSameThread:
  // Thread B is the permanently bound JS thread, blocked while Thread A (e.g. main thread)
  // runs serialized JS and drains remoteDrops_. Queued owner nodes belonging to Thread B
  // must stay queued (not cleared/recycled into sharedFree_ or subtracted from
  // sharedRefBalance_), so surviving aliases on Thread B remain intact and post-teardown
  // shared handles do not trigger premature HandlePool deletion.
  std::atomic<int> stateDestroyed{0};
  auto rt = ibex::makeIbexRuntime();

  // Keep a pre-bind shared handle alive past runtime teardown to verify sharedRefBalance_
  // is never undercounted when owner nodes are requeued on Thread A.
  auto outlivingShared = std::make_unique<jsi::Object>(*rt);

  std::mutex mu;
  std::condition_variable cv;
  int phase = 0; // 0: setup on B, 1: B blocked & A runs JS, 2: A done & B resumes

  std::unique_ptr<jsi::Object> droppedAliasFromB;
  std::unique_ptr<jsi::Object> singleRefFromB;

  std::thread jsThread([&]() {
    auto* rtImpl = static_cast<ibex::detail::IbexRuntime*>(rt.get());
    ibex::bindIbexRuntimeToCurrentThread(*rt);
    assert(rtImpl->isHandlePoolBoundToCurrentThread());

    // Create an owner object with two aliases sharing one node (ownerRefs == 2).
    auto objA = jsi::Object(*rt);
    objA.setProperty(*rt, "tag", "live-owner-value");
    objA.setNativeState(*rt, std::make_shared<TrackingNativeState>(&stateDestroyed));
    jsi::Value survivingAliasB(*rt, objA);
    droppedAliasFromB = std::make_unique<jsi::Object>(std::move(objA));

    // Also create a single-ref owner object (ownerRefs == 1) to drop on Thread A.
    auto objC = jsi::Object(*rt);
    objC.setProperty(*rt, "tag", "single-ref");
    objC.setNativeState(*rt, std::make_shared<TrackingNativeState>(&stateDestroyed));
    singleRefFromB = std::make_unique<jsi::Object>(std::move(objC));

    // Hand off to Thread A and block Thread B (just like executeNowOnTheSameThread).
    {
      std::lock_guard<std::mutex> lk(mu);
      phase = 1;
    }
    cv.notify_one();

    {
      std::unique_lock<std::mutex> lk(mu);
      cv.wait(lk, [&]() { return phase == 2; });
    }

    // Thread B resumes: survivingAliasB must still point to the exact original object.
    assert(survivingAliasB.isObject());
    auto survivingObj = survivingAliasB.asObject(*rt);
    auto tag = survivingObj.getProperty(*rt, "tag");
    assert(tag.isString() && tag.asString(*rt).utf8(*rt) == "live-owner-value");
    assert(survivingObj.hasNativeState(*rt));

    // Draining on Thread B now processes both queued owner nodes:
    // - survivingAliasB's node decrements ownerRefs 2 -> 1 (stays live)
    // - singleRefFromB's node decrements ownerRefs 1 -> 0 (recycled, GC reclaims NativeState)
    assert(rt->drainMicrotasks());
    assert(rtImpl->handlePoolRemoteDropCount() == 0);
    rt->instrumentation().collectGarbage("");
    assert(stateDestroyed.load(std::memory_order_seq_cst) == 1);

    // Drop the last surviving reference to survivingAliasB and collect it.
    survivingObj = jsi::Object(*rt);
    survivingAliasB = jsi::Value::undefined();
    rt->instrumentation().collectGarbage("");
    assert(stateDestroyed.load(std::memory_order_seq_cst) == 2);

    // Tear down runtime while outlivingShared is still held on Thread A.
    rt.reset();
  });

  // Wait for Thread B to bind and block.
  {
    std::unique_lock<std::mutex> lk(mu);
    cv.wait(lk, [&]() { return phase == 1; });
  }

  // Drop one alias of the shared owner node and the single-ref owner node on Thread A.
  droppedAliasFromB.reset();
  singleRefFromB.reset();

  // Run serialized JS on Thread A (non-owner thread): allocate/drop shared handles,
  // trigger drainRemoteDropsOnJsThread(), eval JS, and run GC.
  {
    auto* rtImpl = static_cast<ibex::detail::IbexRuntime*>(rt.get());
    assert(!rtImpl->isHandlePoolBoundToCurrentThread());
    for (int i = 0; i < 64; ++i) {
      auto tmp = jsi::Object(*rt);
      tmp.setProperty(*rt, "fromMain", i);
    }
    auto v = evalJs(*rt, "40 + 2");
    assert(v.isNumber() && v.asNumber() == 42.0);
    assert(rt->drainMicrotasks());
    rt->instrumentation().collectGarbage("");
    // Both owner drops from Thread B must remain queued for Thread B; transient shared
    // handles created and dropped on Thread A must have drained cleanly.
    assert(rtImpl->handlePoolRemoteDropCount() == 2);
    assert(stateDestroyed.load(std::memory_order_seq_cst) == 0);
  }

  // Unblock Thread B.
  {
    std::lock_guard<std::mutex> lk(mu);
    phase = 2;
  }
  cv.notify_one();
  jsThread.join();

  // Drop outlivingShared after ~IbexRuntime() completes: must not UAF HandlePool.
  outlivingShared.reset();
  std::printf("[pass] testSynchronousJsOnNonOwnerThreadPreservesOwnerHandles\n");
}

void testFastExtCallReceiverWeakRefAndNativeState() {
  ibex::IbexRuntimeConfig cfg;
  cfg.bindToCreatingThread = true;
  auto rt = ibex::makeIbexRuntime(cfg);

  // 1. Non-global receiver `this` on 0-arg, 2-arg, 4-arg HostFunctions (fastExtCall path),
  //    including GC inside callback and both JSError + std::runtime_error exceptions.
  auto recv = jsi::Object(*rt);
  recv.setProperty(*rt, "base", 100.0);

  auto fn0 = jsi::Function::createFromHostFunction(
      *rt,
      jsi::PropNameID::forAscii(*rt, "getBase"),
      0,
      [](jsi::Runtime& r, const jsi::Value& thisVal, const jsi::Value*, size_t count) {
        assert(count == 0);
        assert(thisVal.isObject());
        auto obj = thisVal.asObject(r);
        r.instrumentation().collectGarbage("");
        return obj.getProperty(r, "base");
      });
  auto fn2 = jsi::Function::createFromHostFunction(
      *rt,
      jsi::PropNameID::forAscii(*rt, "addWithBase"),
      2,
      [](jsi::Runtime& r, const jsi::Value& thisVal, const jsi::Value* args, size_t count) {
        assert(count == 2);
        double base = thisVal.asObject(r).getProperty(r, "base").asNumber();
        return jsi::Value(base + args[0].asNumber() + args[1].asNumber());
      });
  auto fn4 = jsi::Function::createFromHostFunction(
      *rt,
      jsi::PropNameID::forAscii(*rt, "sum4"),
      4,
      [](jsi::Runtime& r, const jsi::Value& thisVal, const jsi::Value* args, size_t count) {
        assert(count == 4);
        double sum = thisVal.asObject(r).getProperty(r, "base").asNumber();
        for (size_t i = 0; i < count; ++i) {
          sum += args[i].asNumber();
        }
        return jsi::Value(sum);
      });
  auto fnThrowJs = jsi::Function::createFromHostFunction(
      *rt,
      jsi::PropNameID::forAscii(*rt, "throwJs"),
      0,
      [](jsi::Runtime& r, const jsi::Value& thisVal, const jsi::Value*, size_t) -> jsi::Value {
        assert(thisVal.isObject());
        throw jsi::JSError(r, "boom-js");
      });
  auto fnThrowStd = jsi::Function::createFromHostFunction(
      *rt,
      jsi::PropNameID::forAscii(*rt, "throwStd"),
      1,
      [](jsi::Runtime&, const jsi::Value& thisVal, const jsi::Value*, size_t) -> jsi::Value {
        assert(thisVal.isObject());
        throw std::runtime_error("boom-std");
      });

  recv.setProperty(*rt, "getBase", std::move(fn0));
  recv.setProperty(*rt, "addWithBase", std::move(fn2));
  recv.setProperty(*rt, "sum4", std::move(fn4));
  recv.setProperty(*rt, "throwJs", std::move(fnThrowJs));
  recv.setProperty(*rt, "throwStd", std::move(fnThrowStd));
  rt->global().setProperty(*rt, "mod", std::move(recv));

  auto r0 = evalJs(*rt, "mod.getBase()");
  assert(r0.isNumber() && r0.asNumber() == 100.0);
  auto r2 = evalJs(*rt, "mod.addWithBase(12, 30)");
  assert(r2.isNumber() && r2.asNumber() == 142.0);
  auto r4 = evalJs(*rt, "mod.sum4(1, 2, 3, 4)");
  assert(r4.isNumber() && r4.asNumber() == 110.0);
  auto rErr = evalJs(*rt, R"(
    let a = "", b = "";
    try { mod.throwJs(); } catch (e) { a = e.message; }
    try { mod.throwStd(1); } catch (e) { b = String(e); }
    a + "|" + b + "|" + mod.addWithBase(5, 6);
  )");
  assert(rErr.isString());
  std::string errStr = rErr.asString(*rt).utf8(*rt);
  assert(errStr.find("boom-js|") == 0);
  assert(errStr.find("boom-std") != std::string::npos);
  assert(errStr.ends_with("|111"));

  // 2. Inline WeakObject::lock (live and cleared after GC) + cached NativeState fast path.
  std::atomic<int> destroyed{0};
  auto state = std::make_shared<TrackingNativeState>(&destroyed);
  auto plain = jsi::Object(*rt);
  assert(!plain.hasNativeState(*rt));

  std::unique_ptr<jsi::WeakObject> weak;
  {
    auto target = jsi::Object(*rt);
    target.setProperty(*rt, "k", 777);
    target.setNativeState(*rt, state);
    assert(target.hasNativeState(*rt));
    assert(target.getNativeState(*rt).get() == state.get());
    for (int i = 0; i < 8; ++i) {
      assert(target.hasNativeState(*rt));
      assert(target.getNativeState(*rt).get() == state.get());
    }
    weak = std::make_unique<jsi::WeakObject>(*rt, target);
    auto lockedLive = weak->lock(*rt);
    assert(lockedLive.isObject());
    assert(lockedLive.asObject(*rt).getProperty(*rt, "k").asNumber() == 777.0);
    assert(lockedLive.asObject(*rt).getNativeState(*rt).get() == state.get());
  }
  state.reset();
  rt->instrumentation().collectGarbage("");
  auto lockedDead = weak->lock(*rt);
  assert(lockedDead.isUndefined());
  assert(destroyed.load(std::memory_order_seq_cst) == 1);

  std::printf("[pass] testFastExtCallReceiverWeakRefAndNativeState\n");
}

struct RecursiveHostObject final : public jsi::HostObject {
  jsi::Value get(jsi::Runtime& r, const jsi::PropNameID& name) override {
    return r.global().getPropertyAsObject(r, "__recHo").getProperty(r, name);
  }
};

struct StackTestArgs {
  jsi::Runtime* rt;
  bool bindThread;
  bool preRegistered;
  bool ok;
  std::string failure;
};

void installStackOverflowGlobals(jsi::Runtime& rt) {
  auto hostOk = jsi::Function::createFromHostFunction(
      rt,
      jsi::PropNameID::forAscii(rt, "hostOk"),
      0,
      [](jsi::Runtime&, const jsi::Value&, const jsi::Value*, size_t) {
        return jsi::Value(42.0);
      });
  rt.global().setProperty(rt, "__hostOk", std::move(hostOk));

  auto hostCall = jsi::Function::createFromHostFunction(
      rt,
      jsi::PropNameID::forAscii(rt, "hostCall"),
      1,
      [](jsi::Runtime& r, const jsi::Value&, const jsi::Value* args, size_t count) {
        assert(count >= 1);
        return args[0].asObject(r).asFunction(r).call(r, args[0]);
      });
  rt.global().setProperty(rt, "__hostCall", std::move(hostCall));

  auto hostSelf = jsi::Function::createFromHostFunction(
      rt,
      jsi::PropNameID::forAscii(rt, "hostSelf"),
      0,
      [](jsi::Runtime& r, const jsi::Value&, const jsi::Value*, size_t) {
        return r.global().getPropertyAsFunction(r, "__hostSelf").call(r);
      });
  rt.global().setProperty(rt, "__hostSelf", std::move(hostSelf));

  auto recHo = jsi::Object::createFromHostObject(rt, std::make_shared<RecursiveHostObject>());
  rt.global().setProperty(rt, "__recHo", std::move(recHo));
}

std::string expectRangeErrorFromDirectCpp(
    jsi::Runtime& rt,
    const char* label,
    const std::function<void()>& fn) {
  try {
    fn();
    return std::string(label) + ":no-throw";
  } catch (const jsi::JSError& e) {
    if (e.value().isObject()) {
      auto nameVal = e.value().asObject(rt).getProperty(rt, "name");
      if (nameVal.isString() && nameVal.asString(rt).utf8(rt) == "RangeError") {
        return "";
      }
    }
    return std::string(label) + ":" + e.getMessage();
  }
}

void* runStackOverflowChecks(void* arg) {
  auto* ctx = static_cast<StackTestArgs*>(arg);
  jsi::Runtime& rt = *ctx->rt;
  if (ctx->bindThread) {
    ibex::bindIbexRuntimeToCurrentThread(rt);
  }
  if (!ctx->preRegistered) {
    installStackOverflowGlobals(rt);
  }

  // Exercise direct C++ HostFunction and HostObject entry points BEFORE any JS closure
  // runs on this thread (covers both fresh runtimes and serialized thread switches).
  auto okBefore = rt.global().getPropertyAsFunction(rt, "__hostOk").call(rt);
  if (!okBefore.isNumber() || okBefore.asNumber() != 42.0) {
    ctx->ok = false;
    ctx->failure = "directHostOkBefore";
    return nullptr;
  }
  for (int i = 0; i < 2; ++i) {
    std::string errFn = expectRangeErrorFromDirectCpp(rt, "directHostSelf", [&]() {
      rt.global().getPropertyAsFunction(rt, "__hostSelf").call(rt);
    });
    if (!errFn.empty()) {
      ctx->ok = false;
      ctx->failure = errFn;
      return nullptr;
    }
    std::string errHo = expectRangeErrorFromDirectCpp(rt, "directHostObj", [&]() {
      rt.global().getPropertyAsObject(rt, "__recHo").getProperty(rt, "loop");
    });
    if (!errHo.empty()) {
      ctx->ok = false;
      ctx->failure = errHo;
      return nullptr;
    }
  }
  auto okAfterDirect = rt.global().getPropertyAsFunction(rt, "__hostOk").call(rt);
  if (!okAfterDirect.isNumber() || okAfterDirect.asNumber() != 42.0) {
    ctx->ok = false;
    ctx->failure = "directHostOkAfter";
    return nullptr;
  }

  auto res = evalJs(rt, R"(
    const cases = {
      hostFnToJs: function r() { return __hostCall(r); },
      hostFnSelf: function () { return __hostSelf(); },
      hostObjSelf: function () { return __recHo.loop; },
      toJSON: function r() { return JSON.stringify({ toJSON: r }); },
      map: function r() { return [1].map(r); },
    };
    const bad = [];
    for (const k in cases) {
      for (let i = 0; i < 2; i++) {
        let name = "none";
        try { cases[k](); } catch (e) { name = e && e.name ? e.name : String(e); }
        if (name !== "RangeError") bad.push(k + "#" + i + ":" + name);
      }
    }
    if ([3, 1, 2].sort((a, b) => a - b).join(",") !== "1,2,3") bad.push("after");
    bad.join(";") || "ok";
  )");
  if (!res.isString() || res.asString(rt).utf8(rt) != "ok") {
    ctx->ok = false;
    ctx->failure = res.isString() ? res.asString(rt).utf8(rt) : "non-string";
  } else {
    ctx->ok = true;
  }
  return nullptr;
}

void runStackThread(size_t stackBytes, StackTestArgs& args, const char* label) {
  pthread_attr_t attr;
  assert(pthread_attr_init(&attr) == 0);
  assert(pthread_attr_setstacksize(&attr, stackBytes) == 0);
  pthread_t tid;
  assert(pthread_create(&tid, &attr, &runStackOverflowChecks, &args) == 0);
  assert(pthread_attr_destroy(&attr) == 0);
  assert(pthread_join(tid, nullptr) == 0);
  if (!args.ok) {
    std::fprintf(
        stderr,
        "stack overflow test (%s) failed (%zu B): %s\n",
        label,
        stackBytes,
        args.failure.c_str());
    assert(false);
  }
}

void testNativeStackOverflowThrowsRangeError() {
  // React Native iOS JS threads use 1 MiB; debug/sanitized frames are several times larger.
  size_t stackBytes = 4u << 20;
  if (const char* env = std::getenv("IBEX_JSI_TEST_STACK_BYTES")) {
    unsigned long parsed = std::strtoul(env, nullptr, 10);
    if (parsed >= (512u << 10)) {
      stackBytes = static_cast<size_t>(parsed);
    }
  }
  // 1. Fresh runtime created on main thread and bound to a dedicated JS thread (direct C++
  //    HostFunction/HostObject calls run before any JS closure primes stack bounds).
  {
    auto rt = ibex::makeIbexRuntime();
    StackTestArgs args{rt.get(), true, false, false, ""};
    runStackThread(stackBytes, args, "fresh-bound-thread");
  }
  // 2. Serialized thread switch on an unbound runtime: prime vm.state.native_low with
  //    Thread A's stack via evalJs, then run direct C++ HostFunction/HostObject calls on
  //    Thread B before any evalJs runs on Thread B.
  {
    auto rt = ibex::makeIbexRuntime();
    installStackOverflowGlobals(*rt);
    auto primed = evalJs(*rt, "1 + 1");
    assert(primed.isNumber() && primed.asNumber() == 2.0);
    StackTestArgs args{rt.get(), false, true, false, ""};
    runStackThread(stackBytes, args, "serialized-thread-switch");
  }
  std::printf("[pass] testNativeStackOverflowThrowsRangeError (%zu KiB)\n", stackBytes / 1024u);
}

struct SimpleHostObject final : public jsi::HostObject {
  int tag;
  explicit SimpleHostObject(int t) : tag(t) {}
  jsi::Value get(jsi::Runtime&, const jsi::PropNameID&) override {
    return jsi::Value(tag);
  }
};

struct RawMutableBuffer final : public jsi::MutableBuffer {
  std::vector<uint8_t> bytes;
  explicit RawMutableBuffer(size_t n) : bytes(n, 0) {}
  size_t size() const override { return bytes.size(); }
  uint8_t* data() override { return bytes.data(); }
};

void testInlineFastPaths() {
  std::atomic<int> drops1{0}, drops2{0}, dropsFallback{0};
  ibex::IbexRuntimeConfig cfg;
  cfg.bindToCreatingThread = true;
  auto rt = ibex::makeIbexRuntime(cfg);

  // 1. Inline NativeState fast paths (plain, cached shape, replace, null, dict, proxy, fallback).
  {
    auto s1 = std::make_shared<TrackingNativeState>(&drops1);
    auto s2 = std::make_shared<TrackingNativeState>(&drops2);
    auto sf = std::make_shared<TrackingNativeState>(&dropsFallback);

    auto empty = jsi::Object(*rt);
    auto* rtImpl = static_cast<ibex::detail::IbexRuntime*>(rt.get());
    assert(!empty.hasNativeState(*rt));
    assert(rtImpl->getNativeState(empty) == nullptr);

    auto o1 = jsi::Object(*rt);
    o1.setProperty(*rt, "a", 1);
    assert(!o1.hasNativeState(*rt));
    assert(!o1.hasNativeState(*rt)); // cached non-dict absent shape hit
    assert(rtImpl->getNativeState(o1) == nullptr);

    o1.setNativeState(*rt, s1);
    assert(o1.hasNativeState(*rt));
    assert(o1.getNativeState(*rt).get() == s1.get());
    // Second object of same shape hits cached NativeState shape slot directly in C++.
    auto o2 = jsi::Object(*rt);
    o2.setProperty(*rt, "a", 2);
    assert(!o2.hasNativeState(*rt));
    o2.setNativeState(*rt, s1);
    for (int i = 0; i < 4; ++i) {
      assert(o1.hasNativeState(*rt));
      assert(o1.getNativeState(*rt).get() == s1.get());
      assert(o2.hasNativeState(*rt));
      assert(o2.getNativeState(*rt).get() == s1.get());
    }
    rt->instrumentation().collectGarbage("");
    assert(o1.hasNativeState(*rt));
    assert(o1.getNativeState(*rt).get() == s1.get());

    // Replace in-place and clear to nullptr.
    o1.setNativeState(*rt, s2);
    assert(o1.hasNativeState(*rt));
    assert(o1.getNativeState(*rt).get() == s2.get());
    o1.setNativeState(*rt, nullptr);
    assert(o1.hasNativeState(*rt));
    assert(o1.getNativeState(*rt) == nullptr);
    s2.reset();
    assert(drops2.load(std::memory_order_seq_cst) == 1);

    // Dictionary-shaped object stays accurate across GC.
    auto dictObj = evalJs(*rt, "(() => { const o = { x: 1, y: 2 }; delete o.x; return o; })()")
                       .asObject(*rt);
    assert(!dictObj.hasNativeState(*rt));
    dictObj.setNativeState(*rt, s1);
    rt->instrumentation().collectGarbage("");
    assert(dictObj.hasNativeState(*rt));
    assert(dictObj.getNativeState(*rt).get() == s1.get());

    // Non-plain fallback (Function): zero-count fast reject, fallback hit, post-GC fast reject.
    auto plainFn = evalJs(*rt, "(function f() { return 1; })").asObject(*rt);
    assert(!plainFn.hasNativeState(*rt));
    {
      auto fnObj = evalJs(*rt, "(function g() { return 2; })").asObject(*rt);
      fnObj.setNativeState(*rt, sf);
      assert(fnObj.hasNativeState(*rt));
      assert(fnObj.getNativeState(*rt).get() == sf.get());
      rt->instrumentation().collectGarbage("");
      assert(fnObj.hasNativeState(*rt));
      assert(fnObj.getNativeState(*rt).get() == sf.get());
    }
    sf.reset();
    rt->instrumentation().collectGarbage("");
    assert(dropsFallback.load(std::memory_order_seq_cst) == 1);
    assert(!plainFn.hasNativeState(*rt));

    // Proxy / HostObject always report false.
    auto jsProxy = evalJs(*rt, "new Proxy({}, {})").asObject(*rt);
    assert(!jsProxy.hasNativeState(*rt));

    // Re-entrant NativeState destructor during in-place replacement on both plain and fallback objects.
    struct ReentrantState final : public jsi::NativeState {
      jsi::Runtime* rt;
      jsi::Object* target;
      jsi::NativeState* expectedDuringDrop;
      std::shared_ptr<jsi::NativeState> replacement;
      int* ran;
      ReentrantState(
          jsi::Runtime* r,
          jsi::Object* t,
          jsi::NativeState* exp,
          std::shared_ptr<jsi::NativeState> rep,
          int* hits)
          : rt(r), target(t), expectedDuringDrop(exp), replacement(std::move(rep)), ran(hits) {}
      ~ReentrantState() override {
        (*ran)++;
        auto cur = target->getNativeState(*rt);
        assert(cur.get() == expectedDuringDrop);
        target->setNativeState(*rt, replacement);
      }
    };
    {
      auto rPlain = jsi::Object(*rt);
      auto st2 = std::make_shared<jsi::NativeState>();
      auto st3 = std::make_shared<jsi::NativeState>();
      int hits = 0;
      // Prime shape cache before replacing so C++ tryLookupNativeStateFast is active in destructor.
      rPlain.setNativeState(*rt, std::make_shared<ReentrantState>(rt.get(), &rPlain, st2.get(), st3, &hits));
      assert(rPlain.hasNativeState(*rt));
      assert(rPlain.getNativeState(*rt) != nullptr);
      rPlain.setNativeState(*rt, st2);
      assert(hits == 1);
      assert(rPlain.getNativeState(*rt).get() == st3.get());
    }
    {
      auto rFn = evalJs(*rt, "(function reentrantFb() {})").asObject(*rt);
      auto st2 = std::make_shared<jsi::NativeState>();
      auto st3 = std::make_shared<jsi::NativeState>();
      int hits = 0;
      rFn.setNativeState(*rt, std::make_shared<ReentrantState>(rt.get(), &rFn, st2.get(), st3, &hits));
      assert(rFn.hasNativeState(*rt));
      rFn.setNativeState(*rt, st2);
      assert(hits == 1);
      assert(rFn.getNativeState(*rt).get() == st3.get());
    }
  }

  // 2. Inline hasProperty(PropNameID) & hasProperty(String) hit, miss, proto-epoch, Proxy, getter.
  {
    auto kHit = jsi::PropNameID::forAscii(*rt, "presentKey");
    auto kMiss = jsi::PropNameID::forAscii(*rt, "missingKey");
    auto sHit = jsi::String::createFromAscii(*rt, "presentKey");
    auto sMiss = jsi::String::createFromAscii(*rt, "missingKey");

    auto a = jsi::Object(*rt);
    a.setProperty(*rt, kHit, 10);
    auto b = jsi::Object(*rt);
    b.setProperty(*rt, kHit, 20);

    // Populate hit and miss ICs, then exercise both PropNameID and String fast paths.
    assert(a.hasProperty(*rt, kHit));
    assert(b.hasProperty(*rt, kHit));
    assert(!a.hasProperty(*rt, kMiss));
    assert(!b.hasProperty(*rt, kMiss));
    assert(a.hasProperty(*rt, sHit));
    assert(b.hasProperty(*rt, sHit));
    assert(!a.hasProperty(*rt, sMiss));
    assert(!b.hasProperty(*rt, sMiss));

    // Adding the missing property transitions shape and flips hasProperty to true.
    a.setProperty(*rt, kMiss, 99);
    assert(a.hasProperty(*rt, kMiss));
    assert(a.hasProperty(*rt, sMiss));
    assert(!b.hasProperty(*rt, kMiss));

    // Deleting converts to dictionary shape and flips back to false.
    a.deleteProperty(*rt, kMiss);
    assert(!a.hasProperty(*rt, kMiss));
    assert(!a.hasProperty(*rt, sMiss));

    // Mutating Object.prototype bumps proto_epoch and invalidates miss IC immediately.
    evalJs(*rt, "Object.prototype.missingKey = 123;");
    assert(b.hasProperty(*rt, kMiss));
    assert(b.hasProperty(*rt, sMiss));
    evalJs(*rt, "delete Object.prototype.missingKey;");
    assert(!b.hasProperty(*rt, kMiss));
    assert(!b.hasProperty(*rt, sMiss));

    // Proxy on prototype chain must never be negatively cached.
    auto pObj = evalJs(*rt, R"(
      globalThis.__proxyHasFlag = false;
      Object.create(new Proxy({}, { has() { return globalThis.__proxyHasFlag; } }))
    )").asObject(*rt);
    auto kDyn = jsi::PropNameID::forAscii(*rt, "dynKey");
    auto sDyn = jsi::String::createFromAscii(*rt, "dynKey");
    assert(!pObj.hasProperty(*rt, kDyn));
    assert(!pObj.hasProperty(*rt, sDyn));
    evalJs(*rt, "globalThis.__proxyHasFlag = true;");
    assert(pObj.hasProperty(*rt, kDyn));
    assert(pObj.hasProperty(*rt, sDyn));

    // Own accessor property: hasProperty == true AND getProperty must still invoke getter.
    auto gObj = evalJs(*rt, R"(
      globalThis.__getterHits = 0;
      const g = {};
      Object.defineProperty(g, "acc", {
        enumerable: true,
        get() { globalThis.__getterHits++; return 777; }
      });
      g
    )").asObject(*rt);
    auto kAcc = jsi::PropNameID::forAscii(*rt, "acc");
    assert(gObj.hasProperty(*rt, kAcc));
    assert(gObj.getProperty(*rt, kAcc).asNumber() == 777.0);
    assert(evalJs(*rt, "globalThis.__getterHits").asNumber() == 1.0);

    // Same own properties with different prototypes: miss on o1 must not mask hit on o2.
    evalJs(*rt, R"(
      const p1 = {};
      const p2 = { protoOnly: 42 };
      globalThis.__diffProto1 = Object.create(p1);
      globalThis.__diffProto1.sharedOwn = 1;
      globalThis.__diffProto2 = Object.create(p2);
      globalThis.__diffProto2.sharedOwn = 2;
    )");
    auto dp1 = rt->global().getPropertyAsObject(*rt, "__diffProto1");
    auto dp2 = rt->global().getPropertyAsObject(*rt, "__diffProto2");
    auto kProtoOnly = jsi::PropNameID::forAscii(*rt, "protoOnly");
    auto sProtoOnly = jsi::String::createFromAscii(*rt, "protoOnly");
    assert(!dp1.hasProperty(*rt, kProtoOnly));
    assert(!dp1.hasProperty(*rt, sProtoOnly));
    assert(dp2.hasProperty(*rt, kProtoOnly));
    assert(dp2.hasProperty(*rt, sProtoOnly));
    assert(!dp1.hasProperty(*rt, kProtoOnly));

    // Shared iterator shapes must never share negative miss ICs across iterator kinds.
    evalJs(*rt, R"(
      globalThis.__arrIter = [1].values();
      globalThis.__mapIter = new Map().values();
      Object.getPrototypeOf(globalThis.__mapIter).mapOnlyProp = 99;
    )");
    auto arrIter = rt->global().getPropertyAsObject(*rt, "__arrIter");
    auto mapIter = rt->global().getPropertyAsObject(*rt, "__mapIter");
    auto kMapOnly = jsi::PropNameID::forAscii(*rt, "mapOnlyProp");
    auto sMapOnly = jsi::String::createFromAscii(*rt, "mapOnlyProp");
    assert(!arrIter.hasProperty(*rt, kMapOnly));
    assert(!arrIter.hasProperty(*rt, sMapOnly));
    assert(mapIter.hasProperty(*rt, kMapOnly));
    assert(mapIter.hasProperty(*rt, sMapOnly));
    evalJs(*rt, "delete Object.getPrototypeOf(globalThis.__mapIter).mapOnlyProp;");

    // Boxed String objects share a shape; missing index on short string must not mask longer string.
    auto bShort = evalJs(*rt, "new String('a')").asObject(*rt);
    auto bLong = evalJs(*rt, "new String('abc')").asObject(*rt);
    auto kIdx1 = jsi::PropNameID::forAscii(*rt, "1");
    auto sIdx1 = jsi::String::createFromAscii(*rt, "1");
    assert(!bShort.hasProperty(*rt, kIdx1));
    assert(!bShort.hasProperty(*rt, sIdx1));
    assert(bLong.hasProperty(*rt, kIdx1));
    assert(bLong.hasProperty(*rt, sIdx1));

    // Re-entrant Proxy `has` trap mutating receiver & prototype must not poison plain `{ secret: 1 }`.
    auto trapObj = evalJs(*rt, R"(
      (() => {
        const o = Object.create(new Proxy({}, {
          has() {
            Object.setPrototypeOf(o, Object.prototype);
            o.secret = 1;
            return false;
          }
        }));
        return o;
      })()
    )").asObject(*rt);
    auto plainSecret = evalJs(*rt, "({ secret: 1 })").asObject(*rt);
    auto kSecret = jsi::PropNameID::forAscii(*rt, "secret");
    auto sSecret = jsi::String::createFromAscii(*rt, "secret");
    assert(!trapObj.hasProperty(*rt, kSecret));
    assert(plainSecret.hasProperty(*rt, kSecret));
    assert(plainSecret.hasProperty(*rt, sSecret));
  }

  // 3. Inline isHostObject / getHostObject and isHostFunction / getHostFunction.
  {
    auto ho1 = std::make_shared<SimpleHostObject>(11);
    auto ho2 = std::make_shared<SimpleHostObject>(22);
    {
      auto obj1 = jsi::Object::createFromHostObject(*rt, ho1);
      assert(obj1.isHostObject(*rt));
      assert(obj1.getHostObject<SimpleHostObject>(*rt)->tag == 11);
      rt->instrumentation().collectGarbage("");
      assert(obj1.isHostObject(*rt));
      assert(obj1.getHostObject<SimpleHostObject>(*rt)->tag == 11);
    }
    rt->instrumentation().collectGarbage("");
    auto obj2 = jsi::Object::createFromHostObject(*rt, ho2);
    assert(obj2.isHostObject(*rt));
    assert(obj2.getHostObject<SimpleHostObject>(*rt)->tag == 22);

    auto* rtImpl = static_cast<ibex::detail::IbexRuntime*>(rt.get());
    auto plain = jsi::Object(*rt);
    assert(!plain.isHostObject(*rt));
    bool threwHo = false;
    try {
      (void)rtImpl->getHostObject(plain);
    } catch (const jsi::JSINativeException&) {
      threwHo = true;
    }
    assert(threwHo);

    auto hf = jsi::Function::createFromHostFunction(
        *rt,
        jsi::PropNameID::forAscii(*rt, "inlineHf"),
        1,
        [](jsi::Runtime&, const jsi::Value&, const jsi::Value* args, size_t n) {
          return jsi::Value(n > 0 ? args[0].asNumber() * 3.0 : 0.0);
        });
    assert(hf.isHostFunction(*rt));
    rt->instrumentation().collectGarbage("");
    assert(hf.isHostFunction(*rt));
    jsi::Value arg(7.0);
    auto hfRes = hf.getHostFunction(*rt)(*rt, jsi::Value::undefined(), &arg, 1);
    assert(hfRes.asNumber() == 21.0);

    auto jsFn = evalJs(*rt, "(x => x + 1)").asObject(*rt).asFunction(*rt);
    assert(!jsFn.isHostFunction(*rt));
    auto builtinFn = evalJs(*rt, "Math.abs").asObject(*rt).asFunction(*rt);
    assert(!builtinFn.isHostFunction(*rt));
    bool threwHf = false;
    try {
      (void)rtImpl->getHostFunction(builtinFn);
    } catch (const jsi::JSINativeException&) {
      threwHf = true;
    }
    assert(threwHf);
  }

  // 4 & 5. Inline createStringFromUtf16, utf16(String), and StringSliceCell/External utf8/length.
  {
    auto* rtImpl = static_cast<ibex::detail::IbexRuntime*>(rt.get());

    auto sEmpty = jsi::String::createFromUtf16(*rt, u"", 0);
    assert(sEmpty.utf16(*rt).empty());
    assert(sEmpty.utf8(*rt).empty());
    assert(rtImpl->length(sEmpty) == 0);

    const std::u16string uAscii = u"hello_utf16_ascii_1234567890";
    auto sAscii = jsi::String::createFromUtf16(*rt, uAscii);
    assert(sAscii.utf16(*rt) == uAscii);
    assert(sAscii.utf8(*rt) == "hello_utf16_ascii_1234567890");
    assert(rtImpl->length(sAscii) == uAscii.size());

    const std::u16string uLatin1 = {u'c', u'a', u'f', static_cast<char16_t>(0x00e9), static_cast<char16_t>(0x00ff)};
    auto sLatin1 = jsi::String::createFromUtf16(*rt, uLatin1);
    assert(sLatin1.utf16(*rt) == uLatin1);
    assert(sLatin1.utf8(*rt) == std::string("caf\xc3\xa9\xc3\xbf"));
    assert(rtImpl->length(sLatin1) == uLatin1.size());

    const std::u16string uWide = {u'A', static_cast<char16_t>(0x2603), static_cast<char16_t>(0xd83d), static_cast<char16_t>(0xde80), static_cast<char16_t>(0xd800)};
    auto sWide = jsi::String::createFromUtf16(*rt, uWide);
    assert(sWide.utf16(*rt) == uWide);
    assert(rtImpl->length(sWide) == uWide.size());

    // Long (>16 KiB byte length) 2-byte StringExternalCell UTF-16 string.
    std::u16string uLong(10000, static_cast<char16_t>(0x2603));
    uLong[0] = u'S';
    uLong[9999] = u'E';
    auto sLong = jsi::String::createFromUtf16(*rt, uLong);
    assert(sLong.utf16(*rt) == uLong);
    assert(rtImpl->length(sLong) == 10000);

    // StringSliceCell (>= 64 bytes) for ASCII, Latin-1 (non-ASCII), 2-byte UTF-16, and external parent.
    auto asciiSlice = evalJs(
                          *rt,
                          "('a'.repeat(200) + 'slice_target_0123456789_'.repeat(4) + 'b'.repeat(200)).slice(200, 280)")
                          .asString(*rt);
    const std::string expectedAsciiSlice =
        std::string("slice_target_0123456789_slice_target_0123456789_slice_target_0123456789_slice_ta");
    assert(expectedAsciiSlice.size() == 80);
    assert(asciiSlice.utf8(*rt) == expectedAsciiSlice);
    assert(asciiSlice.utf16(*rt) == std::u16string(expectedAsciiSlice.begin(), expectedAsciiSlice.end()));
    assert(rtImpl->length(asciiSlice) == 80);

    auto latin1Slice = evalJs(*rt, "('\\u00e9'.repeat(200)).slice(10, 90)").asString(*rt);
    std::string expectedLatin1Utf8;
    expectedLatin1Utf8.reserve(160);
    for (int i = 0; i < 80; ++i) {
      expectedLatin1Utf8.append("\xc3\xa9");
    }
    assert(latin1Slice.utf8(*rt) == expectedLatin1Utf8);
    assert(latin1Slice.utf16(*rt) == std::u16string(80, static_cast<char16_t>(0x00e9)));
    assert(rtImpl->length(latin1Slice) == 80);

    auto wideSlice = evalJs(*rt, "('\\u2603'.repeat(200)).slice(10, 50)").asString(*rt);
    assert(wideSlice.utf16(*rt) == std::u16string(40, static_cast<char16_t>(0x2603)));
    assert(rtImpl->length(wideSlice) == 40);

    auto extSlice = evalJs(*rt, "('x'.repeat(20000) + 'y'.repeat(200)).slice(19950, 20050)").asString(*rt);
    assert(extSlice.utf8(*rt) == std::string(50, 'x') + std::string(50, 'y'));
    assert(extSlice.utf16(*rt) == std::u16string(50, u'x') + std::u16string(50, u'y'));
    assert(rtImpl->length(extSlice) == 100);

    // External (>16 KiB) ASCII and non-ASCII Latin-1 StringExternalCell strings.
    auto extAscii = evalJs(*rt, "'z'.repeat(40000)").asString(*rt);
    assert(extAscii.utf8(*rt) == std::string(40000, 'z'));
    assert(extAscii.utf16(*rt) == std::u16string(40000, u'z'));
    assert(rtImpl->length(extAscii) == 40000);

    auto extLatin1 = evalJs(*rt, "'\\u00e9'.repeat(20000)").asString(*rt);
    auto extLatin1Utf8 = extLatin1.utf8(*rt);
    assert(extLatin1Utf8.size() == 40000);
    assert(static_cast<uint8_t>(extLatin1Utf8[0]) == 0xc3 &&
           static_cast<uint8_t>(extLatin1Utf8[1]) == 0xa9);
    assert(static_cast<uint8_t>(extLatin1Utf8[39998]) == 0xc3 &&
           static_cast<uint8_t>(extLatin1Utf8[39999]) == 0xa9);
    assert(extLatin1.utf16(*rt) == std::u16string(20000, static_cast<char16_t>(0x00e9)));
    assert(rtImpl->length(extLatin1) == 20000);
  }

  // 6. Inline createUint8Array(ArrayBuffer, offset, length) view creation and bounds checks.
  {
    auto mb = std::make_shared<RawMutableBuffer>(32);
    for (uint8_t i = 0; i < 32; ++i) {
      mb->bytes[i] = static_cast<uint8_t>(i + 100);
    }
    auto ab = jsi::ArrayBuffer(*rt, mb);
    auto view = rt->createUint8Array(ab, 4, 12);
    assert(view.isUint8Array(*rt));
    assert(view.length(*rt) == 12);
    assert(view.byteOffset(*rt) == 4);
    assert(view.byteLength(*rt) == 12);
    rt->global().setProperty(*rt, "__u8v", view);
    auto check = evalJs(*rt, "__u8v instanceof Uint8Array && __u8v[0] === 104 && __u8v[11] === 115");
    assert(check.isBool() && check.getBool());
    rt->instrumentation().collectGarbage("");
    evalJs(*rt, "__u8v[2] = 250;");
    assert(mb->bytes[6] == 250);

    bool threwOob = false;
    try {
      (void)rt->createUint8Array(ab, 24, 12);
    } catch (const jsi::JSError&) {
      threwOob = true;
    }
    assert(threwOob);

    // Resizable and detached ArrayBuffers must bypass inline bump and hit Rust fallback cleanly.
    auto resAb = evalJs(*rt, "new ArrayBuffer(16, { maxByteLength: 32 })")
                     .asObject(*rt)
                     .getArrayBuffer(*rt);
    auto resView = rt->createUint8Array(resAb, 2, 8);
    assert(resView.length(*rt) == 8);
    assert(resView.byteOffset(*rt) == 2);

    auto detAb = evalJs(*rt, "(() => { const b = new ArrayBuffer(16); b.transfer(); return b; })()")
                     .asObject(*rt)
                     .getArrayBuffer(*rt);
    bool threwDetached = false;
    try {
      (void)rt->createUint8Array(detAb, 0, 4);
    } catch (const jsi::JSError&) {
      threwDetached = true;
    }
    assert(threwDetached);
  }

  rt.reset();
  assert(drops1.load(std::memory_order_seq_cst) == 1);
  assert(drops2.load(std::memory_order_seq_cst) == 1);
  assert(dropsFallback.load(std::memory_order_seq_cst) == 1);
  std::printf("[pass] testInlineFastPaths\n");
}

void testHostObjectEnumerationAndExternalMemoryPressure() {
  struct CountingHostObject : jsi::HostObject {
    std::atomic<int>* gets;
    std::atomic<int>* drops;
    CountingHostObject(std::atomic<int>* g, std::atomic<int>* d) : gets(g), drops(d) {}
    ~CountingHostObject() override {
      if (drops) {
        drops->fetch_add(1, std::memory_order_seq_cst);
      }
    }
    jsi::Value get(jsi::Runtime&, const jsi::PropNameID&) override {
      int n = gets ? gets->fetch_add(1, std::memory_order_seq_cst) + 1 : 0;
      return jsi::Value(n);
    }
    void set(jsi::Runtime&, const jsi::PropNameID&, const jsi::Value&) override {}
    std::vector<jsi::PropNameID> getPropertyNames(jsi::Runtime& rt) override {
      std::vector<jsi::PropNameID> names;
      names.push_back(jsi::PropNameID::forAscii(rt, "a"));
      names.push_back(jsi::PropNameID::forAscii(rt, "b"));
      names.push_back(jsi::PropNameID::forAscii(rt, "c"));
      return names;
    }
  };

  auto rt = ibex::makeIbexRuntime();

  // 1. HostObject enumeration and existence checks must not invoke HostObject::get.
  std::atomic<int> gets{0};
  std::atomic<int> hoDrops{0};
  {
    auto ho = jsi::Object::createFromHostObject(
        *rt, std::make_shared<CountingHostObject>(&gets, &hoDrops));
    assert(ho.hasProperty(*rt, "a"));
    assert(ho.hasProperty(*rt, "missing"));
    assert(gets.load(std::memory_order_seq_cst) == 0);

    rt->global().setProperty(*rt, "__cho", ho);
    auto ok = evalJs(
        *rt,
        "const ks = Object.keys(__cho);"
        "const fi = []; for (const k in __cho) fi.push(k);"
        "ks.join(',') === 'a,b,c' && fi.join(',') === 'a,b,c'"
        " && ('a' in __cho) && Object.hasOwn(__cho, 'a')"
        " && Object.prototype.hasOwnProperty.call(__cho, 'a')"
        " && Object.prototype.propertyIsEnumerable.call(__cho, 'a')");
    assert(ok.isBool() && ok.getBool());
    assert(gets.load(std::memory_order_seq_cst) == 0);

    auto readOk = evalJs(
        *rt,
        "const vs = Object.values(__cho);"
        "const es = Object.entries(__cho);"
        "const asgn = Object.assign({}, __cho);"
        "const spr = { ...__cho };"
        "vs.length === 3 && es.length === 3"
        " && typeof asgn.a === 'number' && typeof spr.c === 'number'");
    assert(readOk.isBool() && readOk.getBool());
    // values(3) + entries(3) + assign(3) + spread(3) = 12.
    assert(gets.load(std::memory_order_seq_cst) == 12);

    auto descOk = evalJs(
        *rt,
        "const d = Object.getOwnPropertyDescriptor(__cho, 'a');"
        "d && d.value === 13 && d.writable === true && d.enumerable === true && d.configurable === true");
    assert(descOk.isBool() && descOk.getBool());
    assert(gets.load(std::memory_order_seq_cst) == 13);

    evalJs(*rt, "delete globalThis.__cho;");
  }

  // 2. External memory pressure on a few large HostObjects triggers reclamation automatically.
  for (int i = 0; i < 8; ++i) {
    auto ho = jsi::Object::createFromHostObject(
        *rt, std::make_shared<CountingHostObject>(nullptr, &hoDrops));
    rt->setExternalMemoryPressure(ho, 4u * 1024u * 1024u);
  }
  assert(hoDrops.load(std::memory_order_seq_cst) >= 4);

  // 3. Off-thread dropped NativeState objects are drained and reclaimed when pressure hits threshold.
  //    3 live objects * 4 MiB = 12 MiB (below the 16 MiB floor), dropped off-thread, then one more
  //    4 MiB object crosses 16 MiB and drains remote drops before sweeping all 3 dead objects.
  std::atomic<int> nsDrops{0};
  std::vector<jsi::Object> offThreadObjs;
  for (int i = 0; i < 3; ++i) {
    jsi::Object obj(*rt);
    obj.setNativeState(*rt, std::make_shared<TrackingNativeState>(&nsDrops));
    rt->setExternalMemoryPressure(obj, 4u * 1024u * 1024u);
    offThreadObjs.push_back(std::move(obj));
  }
  std::thread dropper([objs = std::move(offThreadObjs)]() mutable { objs.clear(); });
  dropper.join();
  {
    jsi::Object trigger(*rt);
    trigger.setNativeState(*rt, std::make_shared<TrackingNativeState>(&nsDrops));
    rt->setExternalMemoryPressure(trigger, 4u * 1024u * 1024u);
  }
  assert(nsDrops.load(std::memory_order_seq_cst) >= 3);

  rt.reset();
  assert(hoDrops.load(std::memory_order_seq_cst) == 9);
  assert(nsDrops.load(std::memory_order_seq_cst) == 4);
  std::printf("[pass] testHostObjectEnumerationAndExternalMemoryPressure\n");
}

void testHostLocale() {
  ibex::IbexRuntimeConfig cfg;
  cfg.locale = [](char* out, size_t capacity) -> size_t {
    constexpr std::string_view kLocale = "pl_PL";
    assert(capacity >= kLocale.size());
    return kLocale.copy(out, capacity);
  };
  auto rt = ibex::makeIbexRuntime(cfg);
  auto locale = evalJs(*rt, "new Intl.NumberFormat().resolvedOptions().locale");
  assert(locale.asString(*rt).utf8(*rt) == "pl-PL");
  std::printf("[pass] testHostLocale\n");
}

/// Compares the lengths of the strings.
class LengthCollator final : public ibex::IbexCollator {
 public:
  inline static int count = 0;

  LengthCollator() {
    ++count;
  }

  ~LengthCollator() override {
    --count;
  }

  int compare(std::u16string_view left, std::u16string_view right) noexcept override {
    return static_cast<int>(left.size()) - static_cast<int>(right.size());
  }
};

void testHostCollator() {
  ibex::IbexRuntimeConfig cfg;
  cfg.createCollator =
      [](const ibex::IbexCollatorOptions& options) -> std::unique_ptr<ibex::IbexCollator> {
    using Options = ibex::IbexCollatorOptions;
    if (options.locale != "de-AT-u-co-phonebk") {
      return nullptr;
    }
    assert(options.sensitivity == Options::Sensitivity::Accent);
    assert(options.caseFirst == Options::CaseFirst::Lower);
    assert(options.numeric && !options.ignorePunctuation);
    return std::make_unique<LengthCollator>();
  };
  auto rt = ibex::makeIbexRuntime(cfg);
  auto sorted = evalJs(
      *rt,
      "var options = { sensitivity: 'accent', caseFirst: 'lower', numeric: true };"
      "var { compare } = new Intl.Collator('de-AT-u-co-phonebk', options);"
      "['ööö', '', 'öö'].sort(compare).join() + 'z'.localeCompare('ö')");
  assert(sorted.asString(*rt).utf8(*rt) == ",öö,ööö-1");
  assert(LengthCollator::count == 1);
  rt.reset();
  assert(LengthCollator::count == 0);
  std::printf("[pass] testHostCollator\n");
}

#ifdef __APPLE__
/// The expected values are those of Node 26.
void testAppleCollator() {
  using Sensitivity = ibex::IbexCollatorOptions::Sensitivity;
  const auto compare = [](const ibex::IbexCollatorOptions& options,
                          std::u16string_view left,
                          std::u16string_view right) {
    auto collator = ibex::createAppleCollator(options);
    assert(collator);
    const int order = collator->compare(left, right);
    assert(collator->compare(right, left) == -order);
    return order;
  };
  assert(compare({.locale = "pl"}, u"łoś", u"lody") == 1);
  assert(compare({.locale = "pl"}, u"łoś", u"zebra") == -1);
  assert(compare({.locale = "de"}, u"ä", u"z") == -1);
  assert(compare({.locale = "sv"}, u"ä", u"z") == 1);
  assert(compare({.locale = "de"}, u"Äa", u"Ad") == -1);
  assert(compare({.locale = "de-u-co-phonebk"}, u"Äa", u"Ad") == 1);
  assert(compare({.locale = "en"}, u"\u00E9", u"e\u0301") == 0);
  assert(compare({.locale = "yo"}, u"e\u0301\u0323", u"\u1EB9\u0301") == 0);
  // A quadratic time is more than ten seconds for each of these.
  const auto start = std::chrono::steady_clock::now();
  for (const std::u16string_view letter : {u"が", u"\U0002F800", u"\u0344\u034F"}) {
    std::u16string text;
    while (text.size() < 1'000'000) {
      text += letter;
    }
    assert(compare({.locale = "ja"}, u"あ" + text, u"ア" + text) == 0);
  }
  assert(std::chrono::steady_clock::now() - start < std::chrono::seconds(30));
  // The marks are at the end of a piece of 256 units.
  const std::u16string piece(254, u'a');
  assert(compare({.locale = "yo"}, piece + u"e\u0301\u0323", piece + u"\u1EB9\u0301") == 0);
  assert(compare({.locale = "en"}, u"", u"") == 0);
  assert(compare({.locale = "en"}, u"\xD83D", u"a") != 0);
  // The common prefix ends inside a letter.
  assert(compare({.locale = "ko"}, u"사과", u"산") == -1);
  assert(compare({.locale = "zh"}, u"José", u"Jose") == -1);

  // CoreFoundation returns 0 for these.
  assert(compare({.locale = "ar"}, u"مُحَمَّد", u"محمد") == 1);
  assert(compare({.locale = "sv"}, u"þ", u"th") == 1);
  assert(compare({.locale = "en"}, u"a1", u"a１") == -1);
  assert(compare({.locale = "en"}, u"a", u"ａ") == -1);
  assert(compare({.locale = "en"}, u"あ", u"ア") == -1);
  assert(compare({.locale = "ja"}, u"1", u"①") == -1);
  // These are equal in Node too.
  assert(compare({.locale = "ja"}, u"あがa1", u"ｱガａ１") == 0);
  assert(compare({.locale = "ja"}, u"葛", u"葛\U000E0100") == 0);
  // `ゝﾞ` is one letter, also at the end of a piece.
  const auto sound = std::u16string(254, u'あ') + u"ゝﾞ";
  assert(compare({.locale = "ja"}, u"é" + sound, u"e\u0301" + sound) == 0);
  assert(compare({.locale = "ar"}, u"١ محـــمد", u"1 محمد") == 0);
  assert(compare({.locale = "en"}, u"é\u00AD", u"e\u0301") == 0);
  assert(compare({.locale = "en", .numeric = true}, u"a01", u"a1") == 0);

  using CaseFirst = ibex::IbexCollatorOptions::CaseFirst;
  assert(compare({.locale = "en"}, u"a", u"A") == -1);
  assert(compare({.locale = "en", .caseFirst = CaseFirst::Upper}, u"a", u"A") == 1);
  assert(
      compare({.locale = "de-u-co-phonebk", .caseFirst = CaseFirst::Upper}, u"ä", u"Ä") == 1);
  assert(compare({.locale = "da"}, u"a", u"A") == -1);
  assert(compare({.locale = "da", .caseFirst = CaseFirst::Upper}, u"a", u"A") == 1);
  assert(compare({.locale = "en"}, u"a10", u"a2") == -1);
  assert(compare({.locale = "en", .numeric = true}, u"a10", u"a2") == 1);
  assert(compare({.locale = "en", .numeric = true}, u"2", u"18446744073709551617") == -1);
  assert(compare({.locale = "en"}, u"a-b", u"ab") == -1);
  assert(compare({.locale = "en", .ignorePunctuation = true}, u"a - b", u"ab") == 0);
  assert(compare({.locale = "en", .ignorePunctuation = true}, u"a\U0001E95Eb", u"ab") == 0);
  assert(compare({.locale = "th", .ignorePunctuation = true}, u"เด็กๆ", u"เด็ก") == 0);
  assert(
      compare({.locale = "en", .numeric = true, .ignorePunctuation = true}, u"1.10", u"2") == -1);

  // `ñ` is a letter in Spanish, and `n` with an accent in English.
  constexpr struct {
    Sensitivity sensitivity;
    int accent, letterCase, both, spanish, prefix;
  } kLevels[] = {
      {Sensitivity::Base, 0, 0, 0, 1, -1},
      {Sensitivity::Accent, 1, 0, 1, 1, -1},
      {Sensitivity::Case, 0, -1, -1, 1, -1},
      {Sensitivity::Variant, 1, -1, 1, 1, -1},
  };
  for (const auto& level : kLevels) {
    const auto in = [&](const char* locale) {
      return ibex::IbexCollatorOptions{.locale = locale, .sensitivity = level.sensitivity};
    };
    assert(compare(in("en"), u"ñu", u"nu") == level.accent);
    assert(compare(in("en"), u"nu", u"Nu") == level.letterCase);
    assert(compare(in("en"), u"ñu", u"Nu") == level.both);
    assert(compare(in("es"), u"ñu", u"nu") == level.spanish);
    assert(compare(in("en"), u"ñ", u"nu") == level.prefix);
  }
  std::printf("[pass] testAppleCollator\n");
}
#endif

} // namespace

int main() {
  testNonCanonicalNanPackedDoubleArray();
  testCrossThreadFactoryCreationAndExplicitBind();
  testFactoryHandleDroppedConcurrentlyWithJsAndGc();
  testSerialQueueUnboundMultiThreadNoLeaks();
  testOffThreadHandleDropsDuringGcDrainAndTeardown();
  testSynchronousJsOnNonOwnerThreadPreservesOwnerHandles();
  testFastExtCallReceiverWeakRefAndNativeState();
  testNativeStackOverflowThrowsRangeError();
  testInlineFastPaths();
  testHostObjectEnumerationAndExternalMemoryPressure();
  testHostLocale();
  testHostCollator();
#ifdef __APPLE__
  testAppleCollator();
#endif
  std::printf("ALL C++ ADAPTER TESTS PASSED\n");
  return 0;
}
