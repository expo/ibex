#pragma once

#include "FastView.h"
#include "ibex_jsi.h"
#include <jsi/jsi.h>

#ifdef __APPLE__
#include <os/lock.h>
#else
#include <mutex>
#endif

#include <atomic>
#include <cstddef>
#include <cstdint>
#include <memory>
#include <vector>

namespace facebook::ibex::detail {

struct HandlePool;

__attribute__((always_inline)) inline const void* currentThreadTag() noexcept {
#if defined(__APPLE__) && defined(__aarch64__)
  // Darwin ARM64 stores the per-thread TSD array base in TPIDRRO_EL0 (masked ~7;
  // low 3 bits hold CPU/cluster flags). Two instructions, zero call, zero stack frame.
  uintptr_t tsd;
  __asm__ volatile("mrs %0, tpidrro_el0" : "=r"(tsd));
  return reinterpret_cast<const void*>(tsd & ~static_cast<uintptr_t>(7u));
#elif defined(__ANDROID__) && defined(__aarch64__)
  // Bionic ARM64 stores the per-thread TLS pointer in TPIDR_EL0. One instruction, zero call.
  uintptr_t tls;
  __asm__ volatile("mrs %0, tpidr_el0" : "=r"(tls));
  return reinterpret_cast<const void*>(tls);
#else
  static thread_local char tlsTag = 0;
  return &tlsTag;
#endif
}

struct IbexPointerValue final : public facebook::jsi::Runtime::PointerValue {
  static constexpr uint8_t kNoAtomCache = 0xffu;

  struct BorrowedAtomTag {};

  // Cache line 0 (bytes 0x00..0x3f): all hot fields accessed on clone/invalidate/getString/strictEquals/IC.
  // [0x00]: vtable ptr
  uint64_t rawValue;        // [0x08] live GC-traced NaN-boxed Value (kEtagUndefined when free or atom-only)
  HandlePool* pool;         // [0x10]
  std::atomic<const void*> ownerTag; // [0x18] == pool->ownerThreadTag_ iff live owned on owner thread
  uint32_t ownerRefs;       // [0x20] non-atomic refcount touched only on owner thread
  uint32_t cachedAtom;      // [0x24] encoded atom = atom + 1; 0 means uncached
  uint32_t icShapeId;       // [0x28] cached non-dict ObjectCell shape for PropNameID
  uint32_t icSlotInfo;      // [0x2c] low 16 bits = slot; bit 16 = writable non-proto data
  IbexPointerValue* nextFree; // [0x30]
  uint32_t icAddFromShape;  // [0x38] cached add-property pre-transition shape
  uint16_t icAddSlot;       // [0x3c] cached add-property target slot
  uint8_t atomCacheIdx;     // [0x3e]
  uint8_t pad0;             // [0x3f]
  // Cache line 1 (bytes 0x40..0x4f): cold fallback handle and add-property transition fields.
  IbexJsiHandle handle;     // [0x40] permanent slab handle (IBEX_JSI_SLAB_HANDLE_BIT | slabId<<32 | idx)
  uint32_t icAddToShape;    // [0x48] cached add-property post-transition shape
  uint32_t icAddEpoch;      // [0x4c] proto_epoch when add-transition was verified
  uint32_t icMissShapeId;   // [0x50] cached non-dict shape known NOT to have this property
  uint32_t icMissEpoch;     // [0x54] proto_epoch when icMissShapeId was verified

  IbexPointerValue() noexcept
      : rawValue(fast::kEtagUndefined),
        pool(nullptr),
        ownerTag(nullptr),
        ownerRefs(0),
        cachedAtom(0),
        icShapeId(0),
        icSlotInfo(0),
        nextFree(nullptr),
        icAddFromShape(0),
        icAddSlot(0),
        atomCacheIdx(kNoAtomCache),
        pad0(0),
        handle(0),
        icAddToShape(0),
        icAddEpoch(0),
        icMissShapeId(0),
        icMissEpoch(0) {}

  __attribute__((always_inline)) IbexPointerValue(
      BorrowedAtomTag,
      uint32_t atom) noexcept
      : rawValue(fast::kEtagUndefined),
        pool(nullptr),
        ownerTag(nullptr),
        cachedAtom(atom),
        icShapeId(0),
        icAddFromShape(0),
        atomCacheIdx(kNoAtomCache),
        handle(0),
        icMissShapeId(0),
        icMissEpoch(0) {}

  void invalidate() noexcept override;
};

struct HandlePool {
  static constexpr size_t kSlabSize = 256;
  static constexpr size_t kCbMaxDepth = 16;
  static constexpr size_t kCbSlotsPerFrame = 9;
  static constexpr size_t kCbGlobalSlot = kCbMaxDepth * kCbSlotsPerFrame;
  static constexpr size_t kCbBorrowedCount = kCbGlobalSlot + 1;

  std::atomic<const void*> ownerThreadTag_{nullptr};
  IbexJsiRuntime* rt_;
  IbexPointerValue* globalPv_{nullptr};

  __attribute__((always_inline)) bool isOwnerThread() const noexcept {
    const void* owner = ownerThreadTag_.load(std::memory_order_relaxed);
    return owner != nullptr && currentThreadTag() == owner;
  }

  size_t slabCount() noexcept {
    lock();
    size_t n = slabs_.size();
    unlock();
    return n;
  }

  size_t remoteDropCount() const noexcept {
    return remoteDropCount_.load(std::memory_order_acquire);
  }

  void setGlobalNode(IbexPointerValue* pv) noexcept {
    globalPv_ = pv;
  }

  std::atomic<size_t> remoteDropCount_{0};

  // Owner-thread-exclusive lock-free freelist. NEVER touched by non-owner threads while alive.
  IbexPointerValue* ownerFree_{nullptr};

  // Fixed-address borrowed callback nodes (slab 0, registered in VM ext_root_slabs).
  // Slots [0..kCbGlobalSlot-1] hold borrowed HostFunction/HostObject args; [kCbGlobalSlot] holds globalThis.
  std::unique_ptr<IbexPointerValue[]> cbBorrowedNodes_;

#ifdef __APPLE__
  os_unfair_lock lock_ = OS_UNFAIR_LOCK_INIT;
  void lock() noexcept { os_unfair_lock_lock(&lock_); }
  void unlock() noexcept { os_unfair_lock_unlock(&lock_); }
#else
  std::mutex lock_;
  void lock() { lock_.lock(); }
  void unlock() { lock_.unlock(); }
#endif

  std::vector<std::unique_ptr<IbexPointerValue[]>> slabs_;
  IbexPointerValue* sharedFree_{nullptr};
  std::vector<IbexPointerValue*> remoteDrops_;
  std::vector<IbexPointerValue*> drainScratch_;
  size_t sharedRefBalance_{0};
  size_t detachedRemainingRefs_{0};
  bool runtimeAlive_{true};

  explicit HandlePool(IbexJsiRuntime* rt) : rt_(rt) {
    remoteDrops_.reserve(64);
    drainScratch_.reserve(64);

    cbBorrowedNodes_ = std::make_unique<IbexPointerValue[]>(kCbBorrowedCount);
    uint32_t cbSlabId = ibex_jsi_register_cb_slab(
        rt_,
        &cbBorrowedNodes_[0].rawValue,
        kCbBorrowedCount,
        sizeof(IbexPointerValue));
    for (size_t i = 0; i < kCbBorrowedCount; ++i) {
      cbBorrowedNodes_[i].rawValue = fast::kEtagUndefined;
      cbBorrowedNodes_[i].pool = nullptr;
      cbBorrowedNodes_[i].ownerTag.store(nullptr, std::memory_order_relaxed);
      cbBorrowedNodes_[i].handle = cbSlabId != UINT32_MAX
          ? (IBEX_JSI_SLAB_HANDLE_BIT | (static_cast<uint64_t>(cbSlabId) << 32) |
             static_cast<uint64_t>(i))
          : 0;
    }

    // Seed sharedFree_ with the initial 256-node slab. The pool remains unbound (using safe
    // shared nodes only) until the host explicitly binds it to the dedicated JS thread via
    // bindOwnerThreadOnce().
    growSlabLocked();
  }

  // Permanently binds the lock-free owner fast path to the calling JS thread.
  // Must be called at most once, from the dedicated thread that serializes all JS calls, GC,
  // and runtime teardown. Safe no-op if already bound (even if called from another thread).
  __attribute__((noinline)) void bindOwnerThreadOnce() noexcept {
    const void* cur = currentThreadTag();
    lock();
    if (ownerThreadTag_.load(std::memory_order_relaxed) != nullptr) {
      unlock();
      return;
    }
    ownerThreadTag_.store(cur, std::memory_order_release);
    IbexPointerValue* head = sharedFree_;
    sharedFree_ = nullptr;
    while (head != nullptr) {
      IbexPointerValue* next = head->nextFree;
      head->ownerTag.store(cur, std::memory_order_relaxed);
      head->ownerRefs = 0;
      head->nextFree = ownerFree_;
      ownerFree_ = head;
      head = next;
    }
    if (globalPv_ != nullptr &&
        globalPv_->ownerTag.load(std::memory_order_relaxed) == nullptr) {
      globalPv_->ownerTag.store(cur, std::memory_order_relaxed);
      globalPv_->ownerRefs = 1;
      if (sharedRefBalance_ > 0) {
        --sharedRefBalance_;
      }
    }
    unlock();
    // Drain any pre-bind shared drops now that this thread is the exclusive JS thread.
    drainRemoteDropsOnJsThread();
  }

  __attribute__((always_inline)) IbexPointerValue* borrowedGlobalNode() noexcept {
    return &cbBorrowedNodes_[kCbGlobalSlot];
  }

  void growSlabLocked() {
    auto slab = std::make_unique<IbexPointerValue[]>(kSlabSize);
    uint32_t slabId = (runtimeAlive_ && rt_ != nullptr)
        ? ibex_jsi_register_root_slab(
              rt_,
              &slab[0].rawValue,
              kSlabSize,
              sizeof(IbexPointerValue))
        : UINT32_MAX;
    for (size_t i = 0; i < kSlabSize; ++i) {
      slab[i].rawValue = fast::kEtagUndefined;
      slab[i].pool = this;
      slab[i].ownerTag.store(nullptr, std::memory_order_relaxed);
      slab[i].handle = slabId != UINT32_MAX
          ? (IBEX_JSI_SLAB_HANDLE_BIT | (static_cast<uint64_t>(slabId) << 32) |
             static_cast<uint64_t>(i))
          : 0;
      slab[i].nextFree = (i + 1 < kSlabSize) ? &slab[i + 1] : sharedFree_;
    }
    sharedFree_ = &slab[0];
    slabs_.push_back(std::move(slab));
  }

  // Refills ownerFree_ from sharedFree_ (growing a slab if empty) and returns one ready node.
  __attribute__((noinline)) IbexPointerValue* refillOwnerFree() {
    lock();
    if (sharedFree_ == nullptr) {
      growSlabLocked();
    }
    IbexPointerValue* batch = sharedFree_;
    sharedFree_ = nullptr;
    unlock();
    const void* owner = ownerThreadTag_.load(std::memory_order_relaxed);
    IbexPointerValue* first = batch;
    IbexPointerValue* cur = batch->nextFree;
    first->ownerTag.store(owner, std::memory_order_relaxed);
    first->ownerRefs = 1;
    first->nextFree = nullptr;
    while (cur != nullptr) {
      IbexPointerValue* next = cur->nextFree;
      cur->ownerTag.store(owner, std::memory_order_relaxed);
      cur->ownerRefs = 0;
      cur->nextFree = ownerFree_;
      ownerFree_ = cur;
      cur = next;
    }
    return first;
  }

  // Takes one node for a non-owner caller under lock_.
  __attribute__((noinline)) IbexPointerValue* takeSharedNode() {
    lock();
    if (sharedFree_ == nullptr) {
      growSlabLocked();
    }
    IbexPointerValue* node = sharedFree_;
    sharedFree_ = node->nextFree;
    node->nextFree = nullptr;
    node->rawValue = fast::kEtagUndefined;
    node->cachedAtom = 0;
    node->icShapeId = 0;
    node->icSlotInfo = 0;
    node->icAddFromShape = 0;
    node->icAddToShape = 0;
    node->icAddSlot = 0;
    node->icAddEpoch = 0;
    node->icMissShapeId = 0;
    node->icMissEpoch = 0;
    node->ownerRefs = 1;
    node->atomCacheIdx = IbexPointerValue::kNoAtomCache;
    node->ownerTag.store(nullptr, std::memory_order_relaxed);
    ++sharedRefBalance_;
    unlock();
    return node;
  }

  __attribute__((always_inline)) void recycleOnOwner(IbexPointerValue* pv) noexcept {
    pv->rawValue = fast::kEtagUndefined;
    pv->cachedAtom = 0;
    pv->icShapeId = 0;
    pv->icAddFromShape = 0;
    pv->icMissShapeId = 0;
    pv->atomCacheIdx = IbexPointerValue::kNoAtomCache;
    pv->nextFree = ownerFree_;
    ownerFree_ = pv;
  }

  __attribute__((noinline)) void drainRemoteDropsOnJsThread() noexcept {
    if (__builtin_expect(remoteDropCount_.load(std::memory_order_acquire) == 0, 1)) {
      return;
    }
    const void* cur = currentThreadTag();
    drainScratch_.clear();
    lock();
    if (!remoteDrops_.empty()) {
      drainScratch_.swap(remoteDrops_);
      remoteDropCount_.store(0, std::memory_order_release);
    }
    unlock();
    if (drainScratch_.empty()) {
      return;
    }
    size_t sharedFreed = 0;
    size_t requeueCount = 0;
    IbexPointerValue* sharedHead = nullptr;
    IbexPointerValue* sharedTail = nullptr;
    for (IbexPointerValue* pv : drainScratch_) {
      const void* tag = pv->ownerTag.load(std::memory_order_relaxed);
      if (tag == cur) {
        if (--pv->ownerRefs == 0) {
          recycleOnOwner(pv);
        }
      } else if (tag == nullptr) {
        // Shared node (allocated while unbound or on a non-owner thread, e.g. main-thread
        // synchronous JS via RuntimeScheduler::executeNowOnTheSameThread). Safe to clear
        // rawValue here because JS execution and GC are serialized with this drain.
        pv->rawValue = fast::kEtagUndefined;
        pv->cachedAtom = 0;
        pv->icShapeId = 0;
        pv->icSlotInfo = 0;
        pv->icAddFromShape = 0;
        pv->icAddToShape = 0;
        pv->icAddSlot = 0;
        pv->icAddEpoch = 0;
        pv->icMissShapeId = 0;
        pv->icMissEpoch = 0;
        pv->ownerRefs = 0;
        pv->atomCacheIdx = IbexPointerValue::kNoAtomCache;
        pv->nextFree = sharedHead;
        sharedHead = pv;
        if (sharedTail == nullptr) {
          sharedTail = pv;
        }
        ++sharedFreed;
      } else {
        // Owner node belonging to the bound JS thread while JS is running synchronously on
        // another thread (such as iOS main-thread executeNowOnTheSameThread). Keep queued
        // so the bound JS thread decrements ownerRefs and recycles it when it resumes.
        drainScratch_[requeueCount++] = pv;
      }
    }
    if (sharedFreed > 0 || requeueCount > 0) {
      lock();
      if (sharedFreed > 0) {
        sharedTail->nextFree = sharedFree_;
        sharedFree_ = sharedHead;
        if (sharedRefBalance_ >= sharedFreed) {
          sharedRefBalance_ -= sharedFreed;
        } else {
          sharedRefBalance_ = 0;
        }
      }
      if (requeueCount > 0) {
        remoteDrops_.insert(
            remoteDrops_.end(),
            drainScratch_.begin(),
            drainScratch_.begin() + static_cast<std::ptrdiff_t>(requeueCount));
        remoteDropCount_.fetch_add(requeueCount, std::memory_order_release);
      }
      unlock();
    }
    drainScratch_.clear();
  }

  __attribute__((noinline)) void releaseNodeCold(IbexPointerValue* pv) noexcept {
    bool shouldDelete = false;
    lock();
    if (!runtimeAlive_) {
      if (detachedRemainingRefs_ > 0) {
        --detachedRemainingRefs_;
      }
      shouldDelete = (detachedRemainingRefs_ == 0);
      unlock();
      if (shouldDelete) {
        delete this;
      }
      return;
    }
    // Never write `pv->rawValue` or recycle off the JS thread while the runtime is alive:
    // the GC scans and rewrites registered slab slots without holding `lock_`. Queue every
    // cold release (both owner and shared nodes) so the JS thread clears and recycles it.
    remoteDrops_.push_back(pv);
    remoteDropCount_.fetch_add(1, std::memory_order_release);
    unlock();
  }

  void detachRuntime(IbexJsiRuntime* rt) noexcept {
    if (rt != nullptr) {
      ibex_jsi_clear_root_slabs(rt);
    }
    bool shouldDelete = false;
    lock();
    rt_ = nullptr;
    size_t ownerRefsTotal = 0;
    for (const auto& slab : slabs_) {
      for (size_t i = 0; i < kSlabSize; ++i) {
        if (slab[i].ownerTag.load(std::memory_order_relaxed) != nullptr) {
          ownerRefsTotal += slab[i].ownerRefs;
          // Clearing ownerTag routes any post-detach owner-thread invalidate() to releaseNodeCold,
          // eliminating an extra ownerFastPath_ load from the hot invalidate() path.
          slab[i].ownerTag.store(nullptr, std::memory_order_relaxed);
        }
      }
    }
    size_t totalBalance = ownerRefsTotal + sharedRefBalance_;
    size_t pendingRemote = remoteDrops_.size();
    detachedRemainingRefs_ =
        totalBalance > pendingRemote ? (totalBalance - pendingRemote) : 0;
    runtimeAlive_ = false;
    remoteDrops_.clear();
    remoteDropCount_.store(0, std::memory_order_relaxed);
    shouldDelete = (detachedRemainingRefs_ == 0);
    unlock();
    if (shouldDelete) {
      delete this;
    }
  }
};

__attribute__((aligned(64))) inline void IbexPointerValue::invalidate() noexcept {
  if (__builtin_expect(
          ownerTag.load(std::memory_order_relaxed) == currentThreadTag(), 1)) {
    if (__builtin_expect(--ownerRefs != 0, 1)) {
      return;
    }
    pool->recycleOnOwner(this);
    return;
  }
  if (HandlePool* p = pool) {
    p->releaseNodeCold(this);
  }
}

} // namespace facebook::ibex::detail
