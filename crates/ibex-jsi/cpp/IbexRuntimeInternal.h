#pragma once

#include "ibex/IbexRuntime.h"
#include "FastView.h"
#include "HandlePool.h"
#include "ibex_jsi.h"

#include <jsi/instrumentation.h>

#include <cstring>
#include <memory>
#include <new>
#include <stdexcept>
#include <string>
#include <utility>
#include <vector>

namespace facebook::ibex {

namespace detail {

using namespace facebook::jsi;

class IbexPreparedJavaScript final : public PreparedJavaScript {
 public:
  explicit IbexPreparedJavaScript(IbexJsiPreparedScript* raw) : raw_(raw) {}
  ~IbexPreparedJavaScript() override {
    if (raw_ != nullptr) {
      ibex_jsi_prepared_free(raw_);
    }
  }

  IbexJsiPreparedScript* raw() const noexcept {
    return raw_;
  }

 private:
  IbexJsiPreparedScript* raw_;
};

class IbexRuntime;

class IbexInstrumentation final : public Instrumentation {
 public:
  IbexInstrumentation(
      IbexJsiRuntime* rt,
      HandlePool* pool)
      : rt_(rt), pool_(pool) {}

  std::string getRecordedGCStats() override {
    return "";
  }

  std::unordered_map<std::string, int64_t> getHeapInfo(bool) override {
    return {};
  }

  void collectGarbage(std::string) override {
    if (rt_ != nullptr) {
      if (pool_ != nullptr) {
        pool_->drainRemoteDropsOnJsThread();
      }
      ibex_jsi_runtime_collect_garbage(rt_);
    }
  }

  void startTrackingHeapObjectStackTraces(
      std::function<void(
          uint64_t,
          std::chrono::microseconds,
          std::vector<HeapStatsUpdate>)>) override {}

  void stopTrackingHeapObjectStackTraces() override {}

  void startHeapSampling(size_t) override {}
  void stopHeapSampling(std::ostream&) override {}

  void createSnapshotToFile(
      const std::string&,
      const HeapSnapshotOptions&) override {
    throw JSINativeException("IbexInstrumentation does not support V8 heap snapshots");
  }

  void createSnapshotToStream(
      std::ostream&,
      const HeapSnapshotOptions&) override {
    throw JSINativeException("IbexInstrumentation does not support V8 heap snapshots");
  }

  std::string flushAndDisableBridgeTrafficTrace() override {
    return "";
  }

  void writeBasicBlockProfileTraceToFile(const std::string&) const override {}
  void dumpOpcodeStats(std::ostream&) const override {}
  void dumpProfilerSymbolsToFile(const std::string&) const override {}

 private:
  IbexJsiRuntime* rt_;
  HandlePool* pool_;
};

struct HostFunctionBox {
  IbexRuntime* runtime;
  HostFunctionType func;
  uint32_t fastOpId{UINT32_MAX};
};

struct HostObjectBox {
  IbexRuntime* runtime;
  std::shared_ptr<HostObject> hostObject;
  uint32_t fastSlotId{UINT32_MAX};
};

void destroyHostFunctionBox(void* p);

void destroyHostObjectBox(void* p);

inline void destroyNativeStatePtr(void* p) {
  delete static_cast<std::shared_ptr<NativeState>*>(p);
}

inline void destroyMutableBufferPtr(void* p) {
  delete static_cast<std::shared_ptr<MutableBuffer>*>(p);
}

inline void destroyConstBufferPtr(void* p) {
  delete static_cast<std::shared_ptr<const Buffer>*>(p);
}

inline std::string takeBytes(IbexJsiBytes bytes) {
  std::string out;
  if (bytes.data != nullptr && bytes.len > 0) {
    out.assign(reinterpret_cast<const char*>(bytes.data), bytes.len);
  }
  ibex_jsi_bytes_free(bytes);
  return out;
}

inline std::u16string takeUtf16(IbexJsiUtf16 buf) {
  std::u16string out;
  if (buf.data != nullptr && buf.len > 0) {
    out.assign(reinterpret_cast<const char16_t*>(buf.data), buf.len);
  }
  ibex_jsi_utf16_free(buf);
  return out;
}


class IbexRuntime final : public Runtime {
 public:
  explicit IbexRuntime(const IbexRuntimeConfig& config);

  ~IbexRuntime() override;

  ICast* castInterface(const UUID& interfaceUUID) override;

  Instrumentation& instrumentation() override;

  static constexpr UUID kIbexRuntimeUuid{
      0x8b4c92a1u, 0x3e65u, 0x4f71u, 0x9c2eu, 0x5d7a104f8e23ULL};

  void bindOwnerThreadOnce() noexcept {
    if (pool_ != nullptr) {
      pool_->bindOwnerThreadOnce();
    }
  }

  bool isHandlePoolBoundToCurrentThread() const noexcept {
    return pool_ != nullptr && pool_->isOwnerThread();
  }

  size_t handlePoolSlabCount() const noexcept {
    return pool_ != nullptr ? pool_->slabCount() : 0;
  }

  size_t handlePoolRemoteDropCount() const noexcept {
    return pool_ != nullptr ? pool_->remoteDropCount() : 0;
  }

  Value evaluateJavaScript(
      const std::shared_ptr<const Buffer>& buffer,
      const std::string& sourceURL) override;

  std::shared_ptr<const PreparedJavaScript> prepareJavaScript(
      const std::shared_ptr<const Buffer>& buffer,
      std::string sourceURL) override;

  Value evaluatePreparedJavaScript(
      const std::shared_ptr<const PreparedJavaScript>& js) override;

  void queueMicrotask(const Function& callback) override;

  bool drainMicrotasks(int maxMicrotasksHint = -1) override;

  Object global() override;

  std::string description() override;

  bool isInspectable() override;

  PointerValue* cloneSymbol(const PointerValue* pv) override;

  PointerValue* cloneBigInt(const PointerValue* pv) override;

  PointerValue* cloneString(const PointerValue* pv) override;

  PointerValue* cloneObject(const PointerValue* pv) override;

  PointerValue* clonePropNameID(const PointerValue* pv) override;

  __attribute__((noinline)) PropNameID createPropNameIDFromAsciiSlow(
      const char* str,
      size_t length);

  PropNameID createPropNameIDFromAscii(const char* str, size_t length) override;

  __attribute__((noinline)) PropNameID createPropNameIDFromUtf8Slow(
      const uint8_t* utf8,
      size_t length);

  PropNameID createPropNameIDFromUtf8(const uint8_t* utf8, size_t length) override;

  PropNameID createPropNameIDFromUtf16(const char16_t* utf16, size_t length) override;

  PropNameID createPropNameIDFromString(const String& str) override;

  PropNameID createPropNameIDFromSymbol(const Symbol& sym) override;

  std::string utf8(const PropNameID& prop) override;

  std::u16string utf16(const PropNameID& prop) override;

  __attribute__((noinline)) void getAtomDataSlow(
      uint32_t atom,
      void* ctx,
      void (*cb)(void* ctx, bool ascii, const void* data, size_t num));

  void getPropNameIdData(
      const PropNameID& sym,
      void* ctx,
      void (*cb)(void* ctx, bool ascii, const void* data, size_t num)) override;

  bool compare(const PropNameID& a, const PropNameID& b) override;

  std::string symbolToString(const Symbol& sym) override;

  BigInt createBigIntFromInt64(int64_t val) override;

  BigInt createBigIntFromUint64(uint64_t val) override;

  bool bigintIsInt64(const BigInt& bi) override;

  bool bigintIsUint64(const BigInt& bi) override;

  uint64_t truncate(const BigInt& bi) override;

  String bigintToString(const BigInt& bi, int radix) override;

  String createStringFromAscii(const char* str, size_t length) override;

  String createStringFromUtf8(const uint8_t* utf8, size_t length) override;

  String createStringFromUtf16(const char16_t* utf16, size_t length) override;

  std::string utf8(const String& str) override;

  std::u16string utf16(const String& str) override;

  size_t length(const String& str) override;

  __attribute__((noinline)) void getStringDataSlow(
      const String& str,
      const IbexPointerValue* pv,
      void* ctx,
      void (*cb)(void* ctx, bool ascii, const void* data, size_t num));

  void getStringData(
      const String& str,
      void* ctx,
      void (*cb)(void* ctx, bool ascii, const void* data, size_t num)) override;

  Value createValueFromJsonUtf8(const uint8_t* json, size_t length) override;

  Object createObject() override;

  Object createObject(std::shared_ptr<HostObject> ho) override;

  std::shared_ptr<HostObject> getHostObject(const Object& obj) override;

  HostFunctionType& getHostFunction(const Function& func) override;

  Object createObjectWithPrototype(const Value& prototype) override;

  bool hasNativeState(const Object& obj) override;

  std::shared_ptr<NativeState> getNativeState(const Object& obj) override;

  void setNativeState(
      const Object& obj,
      std::shared_ptr<NativeState> state) override;

  void setPrototypeOf(const Object& object, const Value& prototype) override;

  Value getPrototypeOf(const Object& object) override;

  __attribute__((noinline)) Value getPropertySlow(
      const PropNameID& name,
      const IbexPointerValue* np,
      uint64_t objRaw);

  Value getProperty(const Object& obj, const PropNameID& name) override;

  __attribute__((noinline, cold)) Value getPropertyStringSlow(
      const Object& obj,
      const IbexPointerValue* np);

  Value getProperty(const Object& obj, const String& name) override;

  Value getProperty(const Object& obj, const Value& name) override;

  __attribute__((noinline)) bool hasPropertySlow(
      const Object& obj,
      const PropNameID& name,
      const IbexPointerValue* np,
      uint64_t objRaw);

  bool hasProperty(const Object& obj, const PropNameID& name) override;

  __attribute__((noinline, cold)) bool hasPropertyStringSlow(
      const Object& obj,
      const IbexPointerValue* np);

  bool hasProperty(const Object& obj, const String& name) override;

  bool hasProperty(const Object& obj, const Value& name) override;

  void setPropertyValue(
      const Object& obj,
      const PropNameID& name,
      const Value& value) override;

  void setPropertyValue(
      const Object& obj,
      const String& name,
      const Value& value) override;

  void setPropertyValue(
      const Object& obj,
      const Value& name,
      const Value& value) override;

  void deleteProperty(const Object& obj, const PropNameID& name) override;

  void deleteProperty(const Object& obj, const String& name) override;

  void deleteProperty(const Object& obj, const Value& name) override;

  bool isArray(const Object& obj) const override;

  bool isArrayBuffer(const Object& obj) const override;

  bool isTypedArray(const Object& obj) const override;

  bool isUint8Array(const Object& obj) const override;

  bool isFunction(const Object& obj) const override;

  bool isHostObject(const Object& obj) const override;

  bool isHostFunction(const Function& func) const override;

  Array getPropertyNames(const Object& obj) override;

  WeakObject createWeakObject(const Object& obj) override;

  Value lockWeakObject(const WeakObject& weak) override;

  Array createArray(size_t length) override;

  ArrayBuffer createArrayBuffer(std::shared_ptr<MutableBuffer> buffer) override;

  std::shared_ptr<MutableBuffer> tryGetMutableBuffer(
      const ArrayBuffer& arrayBuffer) override;

  size_t size(const Array& arr) override;

  size_t size(const ArrayBuffer& ab) override;

  uint8_t* data(const ArrayBuffer& ab) override;

  bool detached(const ArrayBuffer& ab) override;

  Value getValueAtIndex(const Array& arr, size_t i) override;

  void setValueAtIndexImpl(const Array& arr, size_t i, const Value& value)
      override;

  size_t push(const Array& arr, const Value* elements, size_t count) override;

  ArrayBuffer buffer(const TypedArray& typedArray) override;

  size_t byteOffset(const TypedArray& typedArray) override;

  size_t byteLength(const TypedArray& typedArray) override;

  size_t length(const TypedArray& typedArray) override;

  Uint8Array createUint8Array(size_t length) override;

  Uint8Array createUint8Array(
      const ArrayBuffer& buffer,
      size_t offset,
      size_t length) override;

  Function createFunctionFromHostFunction(
      const PropNameID& name,
      unsigned int paramCount,
      HostFunctionType func) override;

  __attribute__((noinline)) Value callManyArgs(
      uint64_t funcRaw,
      uint64_t thisRaw,
      const Value* args,
      size_t count);

  Value call(
      const Function& func,
      const Value& jsThis,
      const Value* args,
      size_t count) override;

  Value callAsConstructor(
      const Function& func,
      const Value* args,
      size_t count) override;

  bool strictEquals(const Symbol& a, const Symbol& b) const override;

  bool strictEquals(const BigInt& a, const BigInt& b) const override;

  __attribute__((noinline)) bool strictEqualsStringSlow(
      const IbexPointerValue* pa,
      const IbexPointerValue* pb,
      uint64_t va,
      uint64_t vb) const;

  bool strictEquals(const String& a, const String& b) const override;

  bool strictEquals(const Object& a, const Object& b) const override;

  bool instanceOf(const Object& o, const Function& f) override;

  void setExternalMemoryPressure(const Object& obj, size_t amount) override;

  Value createError(const String& msg) override;

  Value createEvalError(const String& msg) override;

  Value createRangeError(const String& msg) override;

  Value createReferenceError(const String& msg) override;

  Value createSyntaxError(const String& msg) override;

  Value createTypeError(const String& msg) override;

  Value createURIError(const String& msg) override;

  void clearFastHostFn(uint32_t opId, HostFunctionBox* box) noexcept {
    if (opId < fastHostFns_.size() && fastHostFns_[opId] == box) {
      fastHostFns_[opId] = nullptr;
    }
  }

  void clearFastHostObj(uint32_t slotId, HostObjectBox* box) noexcept {
    if (slotId < fastHostObjs_.size() && fastHostObjs_[slotId] == box) {
      fastHostObjs_[slotId] = nullptr;
    }
  }

 private:
  Value createErrorKind(uint32_t kind, const String& msg);

  __attribute__((always_inline)) uint32_t tryBumpPlainObject(
      uint32_t protoOff,
      uint32_t shapeId) noexcept {
    constexpr uint32_t kObjSz = sizeof(fast::ObjectCell) + 4u * sizeof(uint32_t);
    uint32_t off = fast::tryNurseryBump(fv_, kObjSz);
    if (__builtin_expect(off == 0, 0)) {
      return 0;
    }
    uint8_t* raw = cageBase_ + off;
    auto* obj = reinterpret_cast<fast::ObjectCell*>(raw);
    obj->header.meta = fast::makeCellMeta(fast::kKindObject, 0, 4);
    obj->header.extra = shapeId;
    obj->overflow = 0;
    obj->proto = protoOff;
    auto* slots = reinterpret_cast<uint64_t*>(raw + sizeof(fast::ObjectCell));
    constexpr uint64_t kEmptyPair =
        static_cast<uint64_t>(fast::kSvEmpty) | (static_cast<uint64_t>(fast::kSvEmpty) << 32);
    slots[0] = kEmptyPair;
    slots[1] = kEmptyPair;
    return off;
  }

  __attribute__((always_inline)) void flushRetired() {
    if (__builtin_expect(
            pool_->remoteDropCount_.load(std::memory_order_relaxed) != 0, 0)) {
      pool_->drainRemoteDropsOnJsThread();
    }
  }

  // Acquires a GC-rooted slab node WITHOUT triggering GC.
  __attribute__((always_inline)) IbexPointerValue* acquireHandleNodeNoGc() {
    if (__builtin_expect(
            pool_->isOwnerThread() && pool_->ownerFree_ != nullptr, 1)) {
      IbexPointerValue* pv = pool_->ownerFree_;
      pool_->ownerFree_ = pv->nextFree;
      pv->ownerRefs = 1;
      return pv;
    }
    return acquireHandleNodeCold();
  }

  __attribute__((noinline)) IbexPointerValue* acquireHandleNodeCold();

  // Transfers an already-pinned legacy FFI handle into a slab node and releases the HostRoot.
  IbexPointerValue* wrapExistingHandle(IbexJsiHandle handle, uint32_t cachedAtom);

  __attribute__((always_inline)) IbexPointerValue* acquireAtomNode(
      uint32_t cachedAtom) {
    IbexPointerValue* pv = acquireHandleNodeNoGc();
    pv->cachedAtom = cachedAtom;
    return pv;
  }

  __attribute__((always_inline)) PointerValue* clonePtr(const PointerValue* pv) {
    auto* ipv = const_cast<IbexPointerValue*>(static_cast<const IbexPointerValue*>(pv));
    if (__builtin_expect(
            ipv->ownerTag.load(std::memory_order_relaxed) == detail::currentThreadTag(), 1)) {
      ++ipv->ownerRefs;
      return ipv;
    }
    return clonePtrSlow(ipv);
  }

  __attribute__((noinline)) PointerValue* clonePtrSlow(IbexPointerValue* ipv);

  template <typename T>
  __attribute__((always_inline)) T makeRaw(uint64_t raw) {
    IbexPointerValue* pv = acquireHandleNodeNoGc();
    pv->rawValue = raw;
    return make<T>(pv);
  }

  template <typename T>
  T makeExistingHandle(IbexJsiHandle handle) {
    return make<T>(wrapExistingHandle(handle, 0));
  }

  PropNameID makeAtomPropName(uint32_t encodedAtom) {
    return make<PropNameID>(acquireAtomNode(encodedAtom));
  }

  static constexpr size_t kAtomCacheSize = 64u;

  static constexpr size_t kAtomCacheMaxLen = 32u;

  static constexpr size_t kNativeStateCacheSize = 64u;

  static constexpr uint32_t kInstanceOfCacheSize = 4u;

  struct NativeStateShapeCacheEntry {
    uint32_t shapeId{0};
    uint32_t slot{UINT32_MAX}; // UINT32_MAX = known absent on this non-dict shape
  };

  __attribute__((always_inline)) static size_t hashShapeId(uint32_t shapeId) noexcept {
    return (static_cast<size_t>(shapeId) * 2654435761u) & (kNativeStateCacheSize - 1u);
  }

  struct AtomCacheEntry {
    uint32_t encodedAtom{0};
    uint32_t icShapeId{0};
    uint32_t icSlotInfo{0};
    uint32_t icAddFromShape{0};
    uint32_t icAddToShape{0};
    uint32_t icAddSlot{0};
    uint32_t icAddEpoch{0};
    uint32_t icMissShapeId{0};
    uint32_t icMissEpoch{0};
    uint8_t len{0};
    uint8_t bytes[kAtomCacheMaxLen]{};
  };

  __attribute__((always_inline)) PropNameID makeCachedAtomPropName(
      const AtomCacheEntry& e,
      uint8_t cacheIdx) {
    IbexPointerValue* pv = acquireAtomNode(e.encodedAtom);
    pv->icShapeId = e.icShapeId;
    pv->icSlotInfo = e.icSlotInfo;
    pv->icMissShapeId = e.icMissShapeId;
    pv->icMissEpoch = e.icMissEpoch;
    pv->atomCacheIdx = cacheIdx;
    return make<PropNameID>(pv);
  }

  struct InstanceOfCacheEntry {
    uint64_t ctorRaw{0};
    uint32_t rpropsOff{0};
    uint32_t rpropsShape{0};
    uint32_t protoSlot{0};
    uint32_t epoch{0};
    uint64_t gcGen{UINT64_MAX};
  };

  __attribute__((always_inline)) static uint8_t hashAtomKey(
      const uint8_t* data,
      size_t len) noexcept {
    if (__builtin_expect(len == 0, 0)) {
      return 0;
    }
    uint32_t h = static_cast<uint32_t>(len) * 2654435761u;
    h ^= static_cast<uint32_t>(data[0]) * 2246822519u;
    h ^= static_cast<uint32_t>(data[len - 1]) * 3266489917u;
    h ^= static_cast<uint32_t>(data[len >> 1]) * 668265263u;
    return static_cast<uint8_t>((h ^ (h >> 16)) & (kAtomCacheSize - 1u));
  }

  __attribute__((always_inline)) static bool inlineBytesEqual32(
      const uint8_t* a,
      const uint8_t* b,
      size_t len) noexcept {
    if (__builtin_expect(len == 0, 0)) {
      return true;
    }
    if (len >= 8) {
      size_t i = 0;
      do {
        uint64_t wa, wb;
        std::memcpy(&wa, a + i, 8);
        std::memcpy(&wb, b + i, 8);
        if (wa != wb) {
          return false;
        }
        i += 8;
      } while (i + 8 <= len);
      if (i < len) {
        uint64_t wa, wb;
        std::memcpy(&wa, a + len - 8, 8);
        std::memcpy(&wb, b + len - 8, 8);
        return wa == wb;
      }
      return true;
    }
    if (len >= 4) {
      uint32_t wa, wb, ta, tb;
      std::memcpy(&wa, a, 4);
      std::memcpy(&wb, b, 4);
      std::memcpy(&ta, a + len - 4, 4);
      std::memcpy(&tb, b + len - 4, 4);
      return ((wa ^ wb) | (ta ^ tb)) == 0;
    }
    if (len >= 2) {
      uint16_t wa, wb;
      std::memcpy(&wa, a, 2);
      std::memcpy(&wb, b, 2);
      return wa == wb && a[len - 1] == b[len - 1];
    }
    return a[0] == b[0];
  }

  __attribute__((always_inline)) static void fillAtomCacheEntry(
      AtomCacheEntry& e,
      const uint8_t* data,
      size_t len,
      uint32_t encodedAtom) noexcept {
    e.encodedAtom = encodedAtom;
    e.icShapeId = 0;
    e.icSlotInfo = 0;
    e.icAddFromShape = 0;
    e.icAddToShape = 0;
    e.icAddSlot = 0;
    e.icAddEpoch = 0;
    e.icMissShapeId = 0;
    e.icMissEpoch = 0;
    e.len = static_cast<uint8_t>(len);
    if (len > 0) {
      std::memcpy(e.bytes, data, len);
    }
  }

  __attribute__((always_inline)) static const IbexPointerValue* pointerOf(
      const Pointer& p) noexcept {
    return static_cast<const IbexPointerValue*>(getPointerValue(p));
  }

  __attribute__((always_inline)) static IbexJsiHandle handleOf(
      const Pointer& p) noexcept {
    const auto* pv = pointerOf(p);
    return pv != nullptr ? pv->handle : 0;
  }

  __attribute__((always_inline)) uint64_t readPointerRaw(
      const Pointer& p) const noexcept {
    const auto* pv = pointerOf(p);
    return __builtin_expect(pv != nullptr, 1) ? pv->rawValue : fast::kEtagUndefined;
  }

  __attribute__((always_inline)) const fast::CellHeader* objectCellHeader(
      const Pointer& p) const noexcept {
    const auto* pv = pointerOf(p);
    if (__builtin_expect(pv != nullptr, 1)) {
      uint64_t raw = pv->rawValue;
      if (__builtin_expect((raw & fast::kPtagMask) == fast::kPtagObject, 1)) {
        return reinterpret_cast<const fast::CellHeader*>(
            cageBase_ + static_cast<uint32_t>(raw));
      }
    }
    return nullptr;
  }

  __attribute__((always_inline)) bool tryEmitInlineStringData(
      const IbexPointerValue* pv,
      void* ctx,
      void (*cb)(void* ctx, bool ascii, const void* data, size_t num)) const {
    uint64_t raw = pv->rawValue;
    if (__builtin_expect((raw & fast::kPtagMask) != fast::kPtagString, 0)) {
      return false;
    }
    const uint8_t* cellRaw = cageBase_ + static_cast<uint32_t>(raw);
    const auto* hdr = reinterpret_cast<const fast::CellHeader*>(cellRaw);
    uint8_t kind = hdr->kind();
    if (__builtin_expect(kind == fast::kKindStringInline, 1)) {
      const auto* sc = reinterpret_cast<const fast::StringInlineCell*>(cellRaw);
      const uint8_t* bytes = cellRaw + sizeof(fast::StringInlineCell);
      uint32_t fl = hdr->flags();
      if (__builtin_expect((fl & fast::kFlagStrAscii) != 0, 1)) {
        cb(ctx, true, bytes, sc->byte_len);
        return true;
      }
      if ((fl & fast::kFlagTwoByte) != 0) {
        cb(ctx, false, bytes, hdr->extra);
        return true;
      }
      if (__builtin_expect(fast::isAsciiBytes(bytes, sc->byte_len), 1)) {
        cb(ctx, true, bytes, sc->byte_len);
        return true;
      }
      return false;
    }
    if (kind == fast::kKindStringExternal) {
      const auto* ec = reinterpret_cast<const fast::StringExternalCell*>(cellRaw);
      if (const fast::EptEntry* entry = fast::resolveGcEptString(fv_, ec->ept_handle)) {
        const uint8_t* bytes = entry->ptr;
        uint32_t fl = hdr->flags();
        if ((fl & fast::kFlagTwoByte) != 0) {
          if ((reinterpret_cast<uintptr_t>(bytes) & 1u) == 0 &&
              entry->byte_len >= static_cast<size_t>(hdr->extra) * 2u) {
            cb(ctx, false, bytes, hdr->extra);
            return true;
          }
          return false;
        }
        if (entry->byte_len >= ec->byte_len &&
            ((fl & fast::kFlagStrAscii) != 0 || fast::isAsciiBytes(bytes, ec->byte_len))) {
          cb(ctx, true, bytes, ec->byte_len);
          return true;
        }
      }
    }
    return false;
  }

  uint32_t ensureAtom(const IbexPointerValue* pv);

  __attribute__((always_inline)) uint64_t valueToRaw(const Value& v) const noexcept {
    if (v.isNumber()) {
      return fast::packDoubleRaw(v.getNumber());
    }
    if (v.isUndefined()) {
      return fast::kEtagUndefined;
    }
    if (v.isNull()) {
      return fast::kEtagNull;
    }
    if (v.isBool()) {
      return v.getBool() ? (fast::kEtagBool | 1ULL) : fast::kEtagBool;
    }
    const auto* pv = static_cast<const IbexPointerValue*>(getPointerValue(v));
    return __builtin_expect(pv != nullptr, 1) ? pv->rawValue : fast::kEtagUndefined;
  }

  static IbexJsiValue toBorrowedCValue(const Value& v) noexcept {
    IbexJsiValue cv{};
    if (v.isUndefined()) {
      cv.kind = IBEX_JSI_UNDEFINED;
    } else if (v.isNull()) {
      cv.kind = IBEX_JSI_NULL;
    } else if (v.isBool()) {
      cv.kind = IBEX_JSI_BOOL;
      cv.data.boolean = v.getBool();
    } else if (v.isNumber()) {
      cv.kind = IBEX_JSI_NUMBER;
      cv.data.number = v.getNumber();
    } else {
      const auto* pv = static_cast<const IbexPointerValue*>(getPointerValue(v));
      cv.data.handle = pv != nullptr ? pv->handle : 0;
      if (v.isSymbol()) {
        cv.kind = IBEX_JSI_SYMBOL;
      } else if (v.isBigInt()) {
        cv.kind = IBEX_JSI_BIGINT;
      } else if (v.isString()) {
        cv.kind = IBEX_JSI_STRING;
      } else {
        cv.kind = IBEX_JSI_OBJECT;
      }
    }
    return cv;
  }

  IbexJsiValue toOwnedCValue(const Value& v);

  // Fast callback return: extracts raw 64-bit Ibex Value bits with zero handle cloning or unpinning.
  __attribute__((always_inline)) IbexJsiValue toReturnCValue(const Value& v) const noexcept {
    IbexJsiValue cv{};
    if (v.isUndefined()) {
      cv.kind = IBEX_JSI_UNDEFINED;
    } else if (v.isNull()) {
      cv.kind = IBEX_JSI_NULL;
    } else if (v.isBool()) {
      cv.kind = IBEX_JSI_BOOL;
      cv.data.boolean = v.getBool();
    } else if (v.isNumber()) {
      cv.kind = IBEX_JSI_NUMBER;
      cv.data.number = v.getNumber();
    } else {
      cv.kind = IBEX_JSI_RAW_VALUE;
      cv.data.handle = valueToRaw(v);
    }
    return cv;
  }

  __attribute__((always_inline)) Value fromRawValue(uint64_t raw) {
    if (raw < fast::kFirstTagBits) {
      double d;
      std::memcpy(&d, &raw, sizeof(d));
      return Value(d);
    }
    if (raw == fast::kEtagUndefined) {
      return Value::undefined();
    }
    if (raw == fast::kEtagNull) {
      return Value::null();
    }
    if ((raw & fast::kEtagMask) == fast::kEtagBool) {
      return Value((raw & 1ULL) != 0);
    }
    uint64_t ptag = raw & fast::kPtagMask;
    IbexPointerValue* pv = acquireHandleNodeNoGc();
    pv->rawValue = raw;
    if (ptag == fast::kPtagObject) {
      return Value(make<Object>(pv));
    }
    if (ptag == fast::kPtagString) {
      return Value(make<String>(pv));
    }
    if (ptag == fast::kPtagBigInt) {
      return Value(make<BigInt>(pv));
    }
    if ((raw & fast::kEtagMask) == fast::kEtagSymbol) {
      return Value(make<Symbol>(pv));
    }
    pv->invalidate();
    return Value::undefined();
  }

  Value fromOwnedCValue(IbexJsiValue cv);

  __attribute__((always_inline)) Value fromCallbackCValue(IbexJsiValue cv) {
    if (__builtin_expect(cv.kind == IBEX_JSI_NUMBER, 1)) {
      return Value(cv.data.number);
    }
    if (cv.kind == IBEX_JSI_GLOBAL) {
      return Value(make<Object>(pool_->borrowedGlobalNode()));
    }
    if (cv.kind == IBEX_JSI_UNDEFINED) {
      return Value::undefined();
    }
    if (cv.kind == IBEX_JSI_BOOL) {
      return Value(cv.data.boolean);
    }
    if (cv.kind == IBEX_JSI_NULL) {
      return Value::null();
    }
    if (__builtin_expect((cv.kind & IBEX_JSI_BORROWED_FLAG) != 0, 1)) {
      IbexPointerValue* sp =
          &pool_->cbBorrowedNodes_[static_cast<size_t>(cv.data.handle)];
      switch (cv.kind & ~IBEX_JSI_BORROWED_FLAG) {
        case IBEX_JSI_OBJECT:
          return Value(make<Object>(sp));
        case IBEX_JSI_STRING:
          return Value(make<String>(sp));
        case IBEX_JSI_BIGINT:
          return Value(make<BigInt>(sp));
        case IBEX_JSI_SYMBOL:
          return Value(make<Symbol>(sp));
        default:
          return Value::undefined();
      }
    }
    return fromOwnedCValue(cv);
  }

  __attribute__((always_inline)) void throwIfError(uint32_t status, IbexJsiError& err) {
    if (__builtin_expect(status == IBEX_JSI_OK, 1)) {
      return;
    }
    throwErrorCold(status, err);
  }

  __attribute__((noinline)) void throwErrorCold(uint32_t status, IbexJsiError& err);

  void registerFastHostFn(uint64_t raw, HostFunctionBox* box) {
    if (__builtin_expect(
            fastExtModId_ != UINT32_MAX &&
                (raw & fast::kPtagMask) == fast::kPtagObject,
            1)) {
      uint32_t boundCap = 0;
      std::memcpy(
          &boundCap,
          cageBase_ + static_cast<uint32_t>(raw) + 12u,
          sizeof(boundCap));
      if (__builtin_expect((boundCap >> 16) == fastExtModId_, 1)) {
        uint32_t opId = boundCap & 0x7fffu;
        if (opId >= fastHostFns_.size()) {
          fastHostFns_.resize(static_cast<size_t>(opId) + 1u, nullptr);
        }
        fastHostFns_[opId] = box;
        box->fastOpId = opId;
      }
    }
  }

  void registerFastHostObj(uint64_t raw, HostObjectBox* box) {
    if (__builtin_expect((raw & fast::kPtagMask) == fast::kPtagObject, 1)) {
      const uint8_t* cellRaw = cageBase_ + static_cast<uint32_t>(raw);
      const auto* proxy = reinterpret_cast<const fast::ProxyCell*>(cellRaw);
      if (proxy->header.kind() == fast::kKindProxy &&
          (proxy->header.meta & fast::kFlagProxyHost) != 0 &&
          proxy->header.extra == 0 && proxy->target != 0) {
        const uint8_t* tRaw = cageBase_ + proxy->target;
        const auto* tHdr = reinterpret_cast<const fast::CellHeader*>(tRaw);
        if (tHdr->kind() == fast::kKindObject && tHdr->aux() >= 1u) {
          uint32_t sv = 0;
          std::memcpy(&sv, tRaw + sizeof(fast::ObjectCell), sizeof(sv));
          if ((sv & fast::kStagMask) == fast::kStagSmi) {
            int32_t idx = static_cast<int32_t>(sv) >> 3;
            if (idx >= 0) {
              uint32_t slotId = static_cast<uint32_t>(idx);
              if (slotId >= fastHostObjs_.size()) {
                fastHostObjs_.resize(static_cast<size_t>(slotId) + 1u, nullptr);
              }
              fastHostObjs_[slotId] = box;
              box->fastSlotId = slotId;
            }
          }
        }
      }
    }
  }

  bool tryLookupNativeStateFast(
      uint64_t objRaw,
      bool& outHas,
      void*& outPtr) const noexcept;

  __attribute__((noinline)) bool lookupNativeStateSlow(
      uint64_t objRaw,
      void*& outPtr);

  union FastArgSlot {
    Value v;
    FastArgSlot() noexcept {}
    ~FastArgSlot() noexcept {}
  };

  __attribute__((always_inline)) void writeFastArgSlot(
      FastArgSlot& slot,
      uint64_t raw,
      size_t cbSlot,
      uint32_t& writtenMask,
      uint32_t bit) noexcept {
    if (__builtin_expect(raw < fast::kFirstTagBits, 1)) {
      double d;
      std::memcpy(&d, &raw, sizeof(d));
      new (&slot.v) Value(d);
      return;
    }
    if (raw == fast::kEtagUndefined) {
      new (&slot.v) Value();
      return;
    }
    if (raw == fast::kEtagNull) {
      new (&slot.v) Value(nullptr);
      return;
    }
    if ((raw & fast::kEtagMask) == fast::kEtagBool) {
      new (&slot.v) Value((raw & 1ULL) != 0);
      return;
    }
    IbexPointerValue* sp = &pool_->cbBorrowedNodes_[cbSlot];
    sp->rawValue = raw;
    writtenMask |= bit;
    uint64_t ptag = raw & fast::kPtagMask;
    if (ptag == fast::kPtagObject) {
      new (&slot.v) Value(make<Object>(sp));
    } else if (ptag == fast::kPtagString) {
      new (&slot.v) Value(make<String>(sp));
    } else if (ptag == fast::kPtagBigInt) {
      new (&slot.v) Value(make<BigInt>(sp));
    } else {
      new (&slot.v) Value(make<Symbol>(sp));
    }
  }

  __attribute__((always_inline)) uint64_t extractAndDestroyFastRet(
      FastArgSlot& slot) const noexcept {
    if (slot.v.isNumber()) {
      return fast::packDoubleRaw(slot.v.getNumber());
    }
    if (slot.v.isUndefined()) {
      return fast::kEtagUndefined;
    }
    if (slot.v.isNull()) {
      return fast::kEtagNull;
    }
    if (slot.v.isBool()) {
      return slot.v.getBool() ? (fast::kEtagBool | 1ULL) : fast::kEtagBool;
    }
    const auto* pv =
        static_cast<const IbexPointerValue*>(getPointerValue(slot.v));
    uint64_t raw = __builtin_expect(pv != nullptr, 1) ? pv->rawValue : fast::kEtagUndefined;
    slot.v.~Value();
    return raw;
  }

  static __attribute__((noinline)) uint64_t invokeFastExtManyArgs(
      IbexRuntime* rt,
      HostFunctionBox* box,
      const Value& cppThis,
      const uint64_t* args,
      uint32_t argc,
      size_t depth);

  static __attribute__((noinline)) void handleFastExtJsError(
      IbexRuntime* rt,
      const JSError& e);

  static __attribute__((noinline)) void handleFastExtStdError(
      IbexRuntime* rt,
      const std::exception& e);

  static __attribute__((noinline)) void handleFastExtUnknownError(
      IbexRuntime* rt);

  static uint64_t fastExtCall(
      void* ctx,
      void* vm_state,
      uint32_t bound_cap,
      uint64_t this_raw,
      const uint64_t* args,
      uint32_t argc,
      int32_t* out_status);

  static __attribute__((noinline)) Value invokeHostFnWithArgs(
      HostFunctionBox* box,
      IbexRuntime* rt,
      const Value& cppThis,
      const IbexJsiValue* args,
      size_t arg_count);

  static __attribute__((noinline)) Value invokeHostFnGeneral(
      HostFunctionBox* box,
      IbexRuntime* rt,
      IbexJsiValue this_val,
      const IbexJsiValue* args,
      size_t arg_count);

  static void hostFunctionCallTrampoline(
      void* user_data,
      IbexJsiValue this_val,
      const IbexJsiValue* args,
      size_t arg_count,
      IbexJsiValue* out_result,
      IbexJsiError* out_err);

  static void hostObjectGetTrampoline(
      void* user_data,
      IbexJsiHandle prop_name,
      uint32_t prop_atom,
      IbexJsiValue* out_result,
      IbexJsiError* out_err);

  static void hostObjectSetTrampoline(
      void* user_data,
      IbexJsiHandle prop_name,
      uint32_t prop_atom,
      IbexJsiValue value,
      IbexJsiError* out_err);

  static void hostObjectKeysTrampoline(
      void* user_data,
      void* list_ctx,
      IbexJsiHandlePushFn push_handle,
      IbexJsiError* out_err);

  IbexJsiRuntime* rt_{nullptr};

  decltype(IbexRuntimeConfig::createCollator) createCollator_;

  const IbexJsiFastView* fv_{nullptr};

  uint8_t* cageBase_{nullptr};

  uint8_t* const* eptEntriesPtr_{nullptr};

  const uint32_t* eptLenPtr_{nullptr};

  HandlePool* pool_{nullptr};

  IbexPointerValue* globalPv_{nullptr};

  uint32_t cachedProtoEpoch_{UINT32_MAX};

  uint32_t cachedPromiseThenEpoch_{UINT32_MAX};

  uint32_t cachedPromiseThenSlot_{UINT32_MAX};

  uint32_t cachedArrayProtoEpoch_{0};

  uint32_t cachedEmptyForInEpoch_{0};

  uint64_t cachedEmptyForInGc_{UINT64_MAX};

  uint32_t cachedMapProtoOff_{0};

  uint32_t cachedSetProtoOff_{0};

  uint32_t instanceOfCacheNext_{0};

  InstanceOfCacheEntry instanceOfCache_[kInstanceOfCacheSize]{};

  uint32_t lastAtomDataId_{0};

  uint8_t lastAtomDataLen_{0};

  uint8_t lastAtomDataBuf_[64]{};

  AtomCacheEntry atomCache_[kAtomCacheSize]{};

  Value undefinedValue_;

  Value borrowedGlobalValue_;

  uint32_t fastExtModId_{UINT32_MAX};

  std::vector<HostFunctionBox*> fastHostFns_;

  std::vector<HostObjectBox*> fastHostObjs_;

  NativeStateShapeCacheEntry nativeStateShapeCache_[kNativeStateCacheSize]{};

  FastArgSlot fastCallArgs_[HandlePool::kCbMaxDepth * 8];

  FastArgSlot fastCallThis_[HandlePool::kCbMaxDepth];

  std::unique_ptr<IbexInstrumentation> instrumentation_;

  uint32_t jsErrorDepth_{0};

};

inline void destroyHostFunctionBox(void* p) {
  auto* box = static_cast<HostFunctionBox*>(p);
  if (box->fastOpId != UINT32_MAX && box->runtime != nullptr) {
    box->runtime->clearFastHostFn(box->fastOpId, box);
  }
  delete box;
}

inline void destroyHostObjectBox(void* p) {
  auto* box = static_cast<HostObjectBox*>(p);
  if (box->fastSlotId != UINT32_MAX && box->runtime != nullptr) {
    box->runtime->clearFastHostObj(box->fastSlotId, box);
  }
  delete box;
}

} // namespace detail
} // namespace facebook::ibex
