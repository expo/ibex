// Standalone C++ regression tests for the Ibex JSI adapter (HandlePool, FastView, PackedDouble NaN).
// Run via: ./crates/ibex-jsi/scripts/test-cpp.sh

#include "ibex/IbexRuntime.h"
#include "IbexRuntimeInternal.h"

#include <jsi/jsi.h>

#include <atomic>
#include <cassert>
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
  std::printf("ALL C++ ADAPTER TESTS PASSED\n");
  return 0;
}
