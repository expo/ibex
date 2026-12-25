#include "IbexRuntimeInternal.h"

namespace facebook::ibex {
namespace detail {

IbexRuntime::IbexRuntime(const IbexRuntimeConfig& config) {
  rt_ = ibex_jsi_runtime_create(config.maxHeapBytes);
  if (rt_ == nullptr) {
    throw JSINativeException("Failed to create IbexJsiRuntime");
  }
  fv_ = ibex_jsi_runtime_fast_view(rt_);
  cageBase_ = fast::cageBase(fv_);
  eptEntriesPtr_ = fv_->ept_entries_ptr;
  eptLenPtr_ = fv_->ept_len_ptr;
  pool_ = new HandlePool(rt_);
  IbexJsiHandle globalH = ibex_jsi_global(rt_);
  uint64_t globalRaw = ibex_jsi_take_handle_raw(rt_, globalH);
  // Allocate globalPv_ as a shared node; only bind ownerThreadTag_ if explicitly requested.
  globalPv_ = pool_->takeSharedNode();
  globalPv_->rawValue = globalRaw;
  pool_->setGlobalNode(globalPv_);
  pool_->borrowedGlobalNode()->rawValue = globalRaw;
  borrowedGlobalValue_ = Value(make<Object>(pool_->borrowedGlobalNode()));
  fastExtModId_ = ibex_jsi_set_fast_ext_call(rt_, &IbexRuntime::fastExtCall, this);
  instrumentation_ = std::make_unique<IbexInstrumentation>(rt_, pool_);
  if (config.bindToCreatingThread) {
    pool_->bindOwnerThreadOnce();
  }
}

IbexRuntime::~IbexRuntime() {
  instrumentation_.reset();
  if (rt_ != nullptr) {
    ibex_jsi_set_fast_ext_call(rt_, nullptr, nullptr);
  }
  fastHostFns_.clear();
  borrowedGlobalValue_ = Value::undefined();
  if (globalPv_ != nullptr) {
    globalPv_->invalidate();
    globalPv_ = nullptr;
  }
  if (pool_ != nullptr) {
    pool_->detachRuntime(rt_);
    pool_ = nullptr;
  }
  if (rt_ != nullptr) {
    ibex_jsi_runtime_destroy(rt_);
    rt_ = nullptr;
  }
}

ICast* IbexRuntime::castInterface(const UUID& interfaceUUID) {
  if (interfaceUUID == IRuntime::uuid) {
    return static_cast<IRuntime*>(this);
  }
  if (interfaceUUID == kIbexRuntimeUuid) {
    return this;
  }
  return Runtime::castInterface(interfaceUUID);
}

Instrumentation& IbexRuntime::instrumentation() {
  return *instrumentation_;
}

namespace {
inline bool isPrecompiledIbexMagic(const uint8_t* p, size_t len) noexcept {
  if (len < 4 || p == nullptr) {
    return false;
  }
  return (p[0] == 'I' && p[1] == 'B' && p[2] == 'C' && p[3] == '0') ||
      (p[0] == 'I' && p[1] == 'B' && p[2] == 'X' && p[3] == 'B');
}
} // namespace

Value IbexRuntime::evaluateJavaScript(
 const std::shared_ptr<const Buffer>& buffer,
 const std::string& sourceURL) {
  if (!buffer) {
    throw JSINativeException("evaluateJavaScript buffer is null");
  }
  flushRetired();
  const size_t len = buffer->size();
  const uint8_t* data = len > 0 ? buffer->data() : nullptr;
  IbexJsiValue out{};
  IbexJsiError err{};
  uint32_t st = IBEX_JSI_OK;
  if (isPrecompiledIbexMagic(data, len)) {
    auto* owner = new std::shared_ptr<const Buffer>(buffer);
    st = ibex_jsi_eval_buffer(
        rt_,
        data,
        len,
        &destroyConstBufferPtr,
        owner,
        sourceURL.data(),
        sourceURL.size(),
        &out,
        &err);
  } else {
    st = ibex_jsi_eval(
        rt_,
        data,
        len,
        sourceURL.data(),
        sourceURL.size(),
        &out,
        &err);
  }
  throwIfError(st, err);
  return fromOwnedCValue(out);
}

std::shared_ptr<const PreparedJavaScript> IbexRuntime::prepareJavaScript(
 const std::shared_ptr<const Buffer>& buffer,
 std::string sourceURL) {
  if (!buffer) {
    throw JSINativeException("prepareJavaScript buffer is null");
  }
  const size_t len = buffer->size();
  const uint8_t* data = len > 0 ? buffer->data() : nullptr;
  IbexJsiError err{};
  IbexJsiPreparedScript* raw = nullptr;
  if (isPrecompiledIbexMagic(data, len)) {
    auto* owner = new std::shared_ptr<const Buffer>(buffer);
    raw = ibex_jsi_prepare_buffer(
        rt_,
        data,
        len,
        &destroyConstBufferPtr,
        owner,
        sourceURL.data(),
        sourceURL.size(),
        &err);
  } else {
    raw = ibex_jsi_prepare(
        rt_,
        data,
        len,
        sourceURL.data(),
        sourceURL.size(),
        &err);
  }
  if (raw == nullptr) {
    throwIfError(err.status != IBEX_JSI_OK ? err.status : IBEX_JSI_ERR_NATIVE, err);
  }
  return std::make_shared<IbexPreparedJavaScript>(raw);
}

Value IbexRuntime::evaluatePreparedJavaScript(
 const std::shared_ptr<const PreparedJavaScript>& js) {
  auto prepared = std::dynamic_pointer_cast<const IbexPreparedJavaScript>(js);
  if (!prepared) {
    throw JSINativeException(
        "PreparedJavaScript was not created by IbexRuntime");
  }
  flushRetired();
  IbexJsiValue out{};
  IbexJsiError err{};
  uint32_t st = ibex_jsi_eval_prepared(rt_, prepared->raw(), &out, &err);
  throwIfError(st, err);
  return fromOwnedCValue(out);
}

void IbexRuntime::queueMicrotask(const Function& callback) {
  IbexJsiError err{};
  uint32_t st = ibex_jsi_queue_microtask(rt_, handleOf(callback), &err);
  throwIfError(st, err);
}

bool IbexRuntime::drainMicrotasks(int maxMicrotasksHint) {
  flushRetired();
  if (__builtin_expect(
          *fv_->c_microtasks_len_ptr == 0 && *fv_->rust_microtasks_len_ptr == 0,
          1)) {
    return true;
  }
  bool drained = true;
  IbexJsiError err{};
  uint32_t st =
      ibex_jsi_drain_microtasks(rt_, maxMicrotasksHint, &drained, &err);
  throwIfError(st, err);
  return drained;
}

Object IbexRuntime::global() {
  return make<Object>(clonePtr(globalPv_));
}

std::string IbexRuntime::description() {
  return "IbexRuntime";
}

bool IbexRuntime::isInspectable() {
  return false;
}

Runtime::PointerValue* IbexRuntime::cloneSymbol(const PointerValue* pv) {
  return clonePtr(pv);
}

Runtime::PointerValue* IbexRuntime::cloneBigInt(const PointerValue* pv) {
  return clonePtr(pv);
}

Runtime::PointerValue* IbexRuntime::cloneString(const PointerValue* pv) {
  return clonePtr(pv);
}

Runtime::PointerValue* IbexRuntime::cloneObject(const PointerValue* pv) {
  return clonePtr(pv);
}

Runtime::PointerValue* IbexRuntime::clonePropNameID(const PointerValue* pv) {
  return clonePtr(pv);
}

__attribute__((noinline)) PropNameID IbexRuntime::createPropNameIDFromAsciiSlow(
 const char* str,
 size_t length) {
  uint32_t atom = 0;
  IbexJsiError err{};
  uint32_t st = ibex_jsi_atom_from_ascii(rt_, str, length, &atom, &err);
  throwIfError(st, err);
  if (__builtin_expect(atom != 0, 1)) {
    if (length <= kAtomCacheMaxLen) {
      const auto* bytes = reinterpret_cast<const uint8_t*>(str);
      uint8_t idx = hashAtomKey(bytes, length);
      AtomCacheEntry& e = atomCache_[idx];
      fillAtomCacheEntry(e, bytes, length, atom);
      return makeCachedAtomPropName(e, idx);
    }
    return makeAtomPropName(atom);
  }
  uint64_t raw = 0;
  st = ibex_jsi_fast_string_from_ascii(rt_, str, length, &raw, &err);
  throwIfError(st, err);
  return makeRaw<PropNameID>(raw);
}

PropNameID IbexRuntime::createPropNameIDFromAscii(const char* str, size_t length) {
  if (length <= kAtomCacheMaxLen) {
    const auto* bytes = reinterpret_cast<const uint8_t*>(str);
    uint8_t idx = hashAtomKey(bytes, length);
    const AtomCacheEntry& e = atomCache_[idx];
    if (e.encodedAtom != 0 && e.len == length &&
        inlineBytesEqual32(e.bytes, bytes, length)) {
      return makeCachedAtomPropName(e, idx);
    }
  }
  return createPropNameIDFromAsciiSlow(str, length);
}

__attribute__((noinline)) PropNameID IbexRuntime::createPropNameIDFromUtf8Slow(
 const uint8_t* utf8,
 size_t length) {
  uint32_t atom = 0;
  IbexJsiError err{};
  uint32_t st = ibex_jsi_atom_from_utf8(rt_, utf8, length, &atom, &err);
  throwIfError(st, err);
  if (__builtin_expect(atom != 0, 1)) {
    if (length <= kAtomCacheMaxLen) {
      uint8_t idx = hashAtomKey(utf8, length);
      AtomCacheEntry& e = atomCache_[idx];
      fillAtomCacheEntry(e, utf8, length, atom);
      return makeCachedAtomPropName(e, idx);
    }
    return makeAtomPropName(atom);
  }
  uint64_t raw = 0;
  st = ibex_jsi_fast_string_from_utf8(rt_, utf8, length, &raw, &err);
  throwIfError(st, err);
  return makeRaw<PropNameID>(raw);
}

PropNameID IbexRuntime::createPropNameIDFromUtf8(const uint8_t* utf8, size_t length) {
  if (length <= kAtomCacheMaxLen) {
    uint8_t idx = hashAtomKey(utf8, length);
    const AtomCacheEntry& e = atomCache_[idx];
    if (e.encodedAtom != 0 && e.len == length &&
        inlineBytesEqual32(e.bytes, utf8, length)) {
      return makeCachedAtomPropName(e, idx);
    }
  }
  return createPropNameIDFromUtf8Slow(utf8, length);
}

PropNameID IbexRuntime::createPropNameIDFromUtf16(const char16_t* utf16, size_t length) {
  uint32_t atom = 0;
  IbexJsiError err{};
  uint32_t st = ibex_jsi_atom_from_utf16(
      rt_, reinterpret_cast<const uint16_t*>(utf16), length, &atom, &err);
  throwIfError(st, err);
  if (__builtin_expect(atom != 0, 1)) {
    return makeAtomPropName(atom);
  }
  uint64_t raw = 0;
  st = ibex_jsi_fast_string_from_utf16(
      rt_, reinterpret_cast<const uint16_t*>(utf16), length, &raw, &err);
  throwIfError(st, err);
  return makeRaw<PropNameID>(raw);
}

PropNameID IbexRuntime::createPropNameIDFromString(const String& str) {
  return make<PropNameID>(clonePtr(getPointerValue(str)));
}

PropNameID IbexRuntime::createPropNameIDFromSymbol(const Symbol& sym) {
  return make<PropNameID>(clonePtr(getPointerValue(sym)));
}

std::string IbexRuntime::utf8(const PropNameID& prop) {
  const auto* pv = pointerOf(prop);
  if (pv == nullptr) {
    return {};
  }
  if (pv->rawValue == fast::kEtagUndefined && pv->cachedAtom != 0) {
    if (__builtin_expect(pv->cachedAtom == lastAtomDataId_, 1)) {
      return lastAtomDataLen_ == 0
          ? std::string()
          : std::string(
                reinterpret_cast<const char*>(lastAtomDataBuf_),
                lastAtomDataLen_);
    }
    const uint8_t* ptr = nullptr;
    size_t len = 0;
    if (ibex_jsi_atom_utf8_view(rt_, pv->cachedAtom, &ptr, &len)) {
      if (len <= sizeof(lastAtomDataBuf_) && fast::isAsciiBytes(ptr, len)) {
        lastAtomDataId_ = pv->cachedAtom;
        lastAtomDataLen_ = static_cast<uint8_t>(len);
        if (len > 0) {
          std::memcpy(lastAtomDataBuf_, ptr, len);
        }
      }
      return len == 0 ? std::string()
                      : std::string(reinterpret_cast<const char*>(ptr), len);
    }
    return {};
  }
  return takeBytes(ibex_jsi_propname_utf8(rt_, pv->handle));
}

std::u16string IbexRuntime::utf16(const PropNameID& prop) {
  const auto* pv = pointerOf(prop);
  if (pv == nullptr) {
    return {};
  }
  if (pv->rawValue == fast::kEtagUndefined && pv->cachedAtom != 0) {
    return takeUtf16(ibex_jsi_atom_utf16(rt_, pv->cachedAtom));
  }
  return takeUtf16(ibex_jsi_propname_utf16(rt_, pv->handle));
}

__attribute__((noinline)) void IbexRuntime::getAtomDataSlow(
    uint32_t atom,
    void* ctx,
    void (*cb)(void* ctx, bool ascii, const void* data, size_t num)) {
  struct CacheCapture {
    IbexRuntime* rt;
    uint32_t atom;
    void* origCtx;
    void (*origCb)(void*, bool, const void*, size_t);
  } cap{this, atom, ctx, cb};
  ibex_jsi_atom_get_data(
      rt_,
      atom,
      &cap,
      [](void* rawCtx, bool ascii, const void* data, size_t num) {
        auto* c = static_cast<CacheCapture*>(rawCtx);
        if (ascii && num <= sizeof(c->rt->lastAtomDataBuf_)) {
          c->rt->lastAtomDataId_ = c->atom;
          c->rt->lastAtomDataLen_ = static_cast<uint8_t>(num);
          if (num > 0) {
            std::memcpy(c->rt->lastAtomDataBuf_, data, num);
          }
        }
        c->origCb(c->origCtx, ascii, data, num);
      });
}

void IbexRuntime::getPropNameIdData(
 const PropNameID& sym,
 void* ctx,
 void (*cb)(void* ctx, bool ascii, const void* data, size_t num)) {
  const auto* pv = pointerOf(sym);
  if (__builtin_expect(pv == nullptr, 0)) {
    cb(ctx, true, nullptr, 0);
    return;
  }
  if (__builtin_expect(pv->rawValue == fast::kEtagUndefined && pv->cachedAtom != 0, 1)) {
    if (__builtin_expect(pv->cachedAtom == lastAtomDataId_, 1)) {
      cb(ctx, true, lastAtomDataBuf_, lastAtomDataLen_);
      return;
    }
    getAtomDataSlow(pv->cachedAtom, ctx, cb);
    return;
  }
  if (tryEmitInlineStringData(pv, ctx, cb)) {
    return;
  }
  ibex_jsi_propname_get_data(rt_, pv->handle, ctx, cb);
}

bool IbexRuntime::compare(const PropNameID& a, const PropNameID& b) {
  const auto* pa = pointerOf(a);
  const auto* pb = pointerOf(b);
  if (pa == pb) {
    return pa != nullptr;
  }
  if (pa == nullptr || pb == nullptr) {
    return false;
  }
  uint32_t atomA = ensureAtom(pa);
  uint32_t atomB = ensureAtom(pb);
  if (atomA != 0 && atomB != 0) {
    return atomA == atomB;
  }
  bool aAtomOnly = (pa->rawValue == fast::kEtagUndefined);
  bool bAtomOnly = (pb->rawValue == fast::kEtagUndefined);
  IbexJsiHandle ha = !aAtomOnly ? pa->handle : ibex_jsi_atom_to_handle(rt_, pa->cachedAtom);
  IbexJsiHandle hb = !bAtomOnly ? pb->handle : ibex_jsi_atom_to_handle(rt_, pb->cachedAtom);
  bool eq = ibex_jsi_propname_compare(rt_, ha, hb);
  if (aAtomOnly && ha != 0) {
    ibex_jsi_release_handles_batch(rt_, &ha, 1);
  }
  if (bAtomOnly && hb != 0) {
    ibex_jsi_release_handles_batch(rt_, &hb, 1);
  }
  return eq;
}

std::string IbexRuntime::symbolToString(const Symbol& sym) {
  return takeBytes(ibex_jsi_symbol_to_string(rt_, handleOf(sym)));
}

BigInt IbexRuntime::createBigIntFromInt64(int64_t val) {
  if (uint32_t off = fast::tryNurseryBump(fv_, sizeof(fast::BigIntCell))) {
    auto* cell = reinterpret_cast<fast::BigIntCell*>(cageBase_ + off);
    cell->header.meta = fast::makeCellMeta(fast::kKindBigInt, 0, 0);
    cell->header.extra = 0;
    cell->inline_i64 = val;
    cell->ept_handle = 0;
    cell->ept_pad = 0;
    return makeRaw<BigInt>(fast::kPtagBigInt | static_cast<uint64_t>(off));
  }
  uint64_t raw = 0;
  IbexJsiError err{};
  uint32_t st = ibex_jsi_fast_bigint_from_i64(rt_, val, &raw, &err);
  throwIfError(st, err);
  return makeRaw<BigInt>(raw);
}

BigInt IbexRuntime::createBigIntFromUint64(uint64_t val) {
  if (__builtin_expect(val <= static_cast<uint64_t>(INT64_MAX), 1)) {
    return createBigIntFromInt64(static_cast<int64_t>(val));
  }
  uint64_t raw = 0;
  IbexJsiError err{};
  uint32_t st = ibex_jsi_fast_bigint_from_u64(rt_, val, &raw, &err);
  throwIfError(st, err);
  return makeRaw<BigInt>(raw);
}

bool IbexRuntime::bigintIsInt64(const BigInt& bi) {
  const auto* pv = pointerOf(bi);
  if (__builtin_expect(pv != nullptr, 1)) {
    uint64_t raw = pv->rawValue;
    if (__builtin_expect((raw & fast::kPtagMask) == fast::kPtagBigInt, 1)) {
      const auto* cell = reinterpret_cast<const fast::BigIntCell*>(
          cageBase_ + static_cast<uint32_t>(raw));
      if (__builtin_expect(cell->header.aux() == 0, 1)) {
        return true;
      }
    }
  }
  return ibex_jsi_bigint_is_i64(rt_, handleOf(bi));
}

bool IbexRuntime::bigintIsUint64(const BigInt& bi) {
  const auto* pv = pointerOf(bi);
  if (__builtin_expect(pv != nullptr, 1)) {
    uint64_t raw = pv->rawValue;
    if (__builtin_expect((raw & fast::kPtagMask) == fast::kPtagBigInt, 1)) {
      const auto* cell = reinterpret_cast<const fast::BigIntCell*>(
          cageBase_ + static_cast<uint32_t>(raw));
      if (__builtin_expect(cell->header.aux() == 0, 1)) {
        return cell->inline_i64 >= 0;
      }
    }
  }
  return ibex_jsi_bigint_is_u64(rt_, handleOf(bi));
}

uint64_t IbexRuntime::truncate(const BigInt& bi) {
  const auto* pv = pointerOf(bi);
  if (__builtin_expect(pv != nullptr, 1)) {
    uint64_t raw = pv->rawValue;
    if (__builtin_expect((raw & fast::kPtagMask) == fast::kPtagBigInt, 1)) {
      const auto* cell = reinterpret_cast<const fast::BigIntCell*>(
          cageBase_ + static_cast<uint32_t>(raw));
      if (__builtin_expect(cell->header.aux() == 0, 1)) {
        return static_cast<uint64_t>(cell->inline_i64);
      }
    }
  }
  return ibex_jsi_bigint_truncate(rt_, handleOf(bi));
}

String IbexRuntime::bigintToString(const BigInt& bi, int radix) {
  IbexJsiHandle h = 0;
  IbexJsiError err{};
  uint32_t st = ibex_jsi_bigint_to_string(rt_, handleOf(bi), radix, &h, &err);
  throwIfError(st, err);
  return makeExistingHandle<String>(h);
}

String IbexRuntime::createStringFromAscii(const char* str, size_t length) {
  if (__builtin_expect(length <= 8192, 1)) {
    uint32_t sz = static_cast<uint32_t>((sizeof(fast::StringInlineCell) + length + 7u) & ~7u);
    if (uint32_t off = fast::tryNurseryBump(fv_, sz)) {
      const auto* bytes = reinterpret_cast<const uint8_t*>(str);
      uint32_t flags = fast::isAsciiBytes(bytes, length) ? fast::kFlagStrAscii : 0u;
      uint8_t* rawCell = cageBase_ + off;
      auto* cell = reinterpret_cast<fast::StringInlineCell*>(rawCell);
      cell->header.meta = fast::makeCellMeta(fast::kKindStringInline, flags, 0);
      cell->header.extra = static_cast<uint32_t>(length);
      cell->hash = 0;
      cell->byte_len = static_cast<uint32_t>(length);
      if (length > 0) {
        std::memcpy(rawCell + sizeof(fast::StringInlineCell), str, length);
      }
      return makeRaw<String>(fast::kPtagString | static_cast<uint64_t>(off));
    }
  }
  uint64_t raw = 0;
  IbexJsiError err{};
  uint32_t st = ibex_jsi_fast_string_from_ascii(rt_, str, length, &raw, &err);
  throwIfError(st, err);
  return makeRaw<String>(raw);
}

String IbexRuntime::createStringFromUtf8(const uint8_t* utf8, size_t length) {
  if (__builtin_expect(length <= 8192 && fast::isAsciiBytes(utf8, length), 1)) {
    uint32_t sz = static_cast<uint32_t>((sizeof(fast::StringInlineCell) + length + 7u) & ~7u);
    if (uint32_t off = fast::tryNurseryBump(fv_, sz)) {
      uint8_t* rawCell = cageBase_ + off;
      auto* cell = reinterpret_cast<fast::StringInlineCell*>(rawCell);
      cell->header.meta = fast::makeCellMeta(fast::kKindStringInline, fast::kFlagStrAscii, 0);
      cell->header.extra = static_cast<uint32_t>(length);
      cell->hash = 0;
      cell->byte_len = static_cast<uint32_t>(length);
      if (length > 0) {
        std::memcpy(rawCell + sizeof(fast::StringInlineCell), utf8, length);
      }
      return makeRaw<String>(fast::kPtagString | static_cast<uint64_t>(off));
    }
  }
  uint64_t raw = 0;
  IbexJsiError err{};
  uint32_t st = ibex_jsi_fast_string_from_utf8(rt_, utf8, length, &raw, &err);
  throwIfError(st, err);
  return makeRaw<String>(raw);
}

String IbexRuntime::createStringFromUtf16(const char16_t* utf16, size_t length) {
  uint64_t raw = 0;
  IbexJsiError err{};
  uint32_t st = ibex_jsi_fast_string_from_utf16(
      rt_, reinterpret_cast<const uint16_t*>(utf16), length, &raw, &err);
  throwIfError(st, err);
  return makeRaw<String>(raw);
}

std::string IbexRuntime::utf8(const String& str) {
  const auto* pv = pointerOf(str);
  if (__builtin_expect(pv != nullptr, 1)) {
    uint64_t raw = pv->rawValue;
    if (__builtin_expect((raw & fast::kPtagMask) == fast::kPtagString, 1)) {
      const uint8_t* cellRaw = cageBase_ + static_cast<uint32_t>(raw);
      const auto* hdr = reinterpret_cast<const fast::CellHeader*>(cellRaw);
      if (hdr->kind() == fast::kKindStringInline &&
          (hdr->flags() & fast::kFlagTwoByte) == 0) {
        const auto* sc = reinterpret_cast<const fast::StringInlineCell*>(cellRaw);
        const uint8_t* bytes = cellRaw + sizeof(fast::StringInlineCell);
        if (__builtin_expect(
                (hdr->flags() & fast::kFlagStrAscii) != 0 ||
                    fast::isAsciiBytes(bytes, sc->byte_len),
                1)) {
          return sc->byte_len == 0
              ? std::string()
              : std::string(reinterpret_cast<const char*>(bytes), sc->byte_len);
        }
      }
    }
  }
  const uint8_t* ptr = nullptr;
  size_t len = 0;
  IbexJsiHandle h = handleOf(str);
  if (ibex_jsi_string_utf8_view(rt_, h, &ptr, &len)) {
    return len == 0 ? std::string()
                    : std::string(reinterpret_cast<const char*>(ptr), len);
  }
  return takeBytes(ibex_jsi_string_utf8(rt_, h));
}

std::u16string IbexRuntime::utf16(const String& str) {
  return takeUtf16(ibex_jsi_string_utf16(rt_, handleOf(str)));
}

size_t IbexRuntime::length(const String& str) {
  const auto* pv = pointerOf(str);
  if (__builtin_expect(pv != nullptr, 1)) {
    uint64_t raw = pv->rawValue;
    if (__builtin_expect((raw & fast::kPtagMask) == fast::kPtagString, 1)) {
      const auto* hdr = reinterpret_cast<const fast::CellHeader*>(
          cageBase_ + static_cast<uint32_t>(raw));
      if (hdr->kind() == fast::kKindStringInline) {
        return hdr->extra;
      }
    }
  }
  return ibex_jsi_string_length(rt_, handleOf(str));
}

__attribute__((noinline)) void IbexRuntime::getStringDataSlow(
 const String& str,
 const IbexPointerValue* pv,
 void* ctx,
 void (*cb)(void* ctx, bool ascii, const void* data, size_t num)) {
  if (pv != nullptr) {
    uint64_t raw = pv->rawValue;
    if ((raw & fast::kPtagMask) == fast::kPtagString) {
      const uint8_t* cellRaw = cageBase_ + static_cast<uint32_t>(raw);
      const auto* hdr = reinterpret_cast<const fast::CellHeader*>(cellRaw);
      uint8_t kind = hdr->kind();
      if (kind == fast::kKindStringInline) {
        const auto* sc = reinterpret_cast<const fast::StringInlineCell*>(cellRaw);
        const uint8_t* bytes = cellRaw + sizeof(fast::StringInlineCell);
        if (fast::isAsciiBytes(bytes, sc->byte_len)) {
          cb(ctx, true, bytes, sc->byte_len);
          return;
        }
      } else if (kind == fast::kKindStringSlice) {
        const auto* sl = reinterpret_cast<const fast::StringSliceCell*>(cellRaw);
        if (sl->parent != 0) {
          const uint8_t* pRaw = cageBase_ + sl->parent;
          const auto* phdr = reinterpret_cast<const fast::CellHeader*>(pRaw);
          uint8_t pkind = phdr->kind();
          const uint8_t* baseBytes = nullptr;
          size_t parentByteLen = 0;
          if (pkind == fast::kKindStringInline) {
            const auto* psc = reinterpret_cast<const fast::StringInlineCell*>(pRaw);
            baseBytes = pRaw + sizeof(fast::StringInlineCell);
            parentByteLen = psc->byte_len;
          } else if (pkind == fast::kKindStringExternal) {
            const auto* pec = reinterpret_cast<const fast::StringExternalCell*>(pRaw);
            if (const fast::EptEntry* entry = fast::resolveGcEptString(fv_, pec->ept_handle)) {
              baseBytes = entry->ptr;
              parentByteLen = entry->byte_len;
            }
          }
          if (baseBytes != nullptr &&
              static_cast<size_t>(sl->byte_offset) + static_cast<size_t>(sl->byte_len) <=
                  parentByteLen) {
            const uint8_t* bytes = baseBytes + sl->byte_offset;
            uint32_t fl = hdr->flags();
            if ((fl & fast::kFlagTwoByte) != 0) {
              if ((reinterpret_cast<uintptr_t>(bytes) & 1u) == 0 &&
                  sl->byte_len >= static_cast<size_t>(hdr->extra) * 2u) {
                cb(ctx, false, bytes, hdr->extra);
                return;
              }
            } else if ((phdr->flags() & fast::kFlagStrAscii) != 0 ||
                       fast::isAsciiBytes(bytes, sl->byte_len)) {
              cb(ctx, true, bytes, sl->byte_len);
              return;
            }
          }
        }
      } else if (kind == fast::kKindStringExternal) {
        const auto* ec = reinterpret_cast<const fast::StringExternalCell*>(cellRaw);
        if (const fast::EptEntry* entry = fast::resolveGcEptString(fv_, ec->ept_handle)) {
          const uint8_t* bytes = entry->ptr;
          uint32_t fl = hdr->flags();
          if ((fl & fast::kFlagTwoByte) != 0) {
            if ((reinterpret_cast<uintptr_t>(bytes) & 1u) == 0 &&
                entry->byte_len >= static_cast<size_t>(hdr->extra) * 2u) {
              cb(ctx, false, bytes, hdr->extra);
              return;
            }
          } else if (entry->byte_len >= ec->byte_len &&
                     ((fl & fast::kFlagStrAscii) != 0 ||
                      fast::isAsciiBytes(bytes, ec->byte_len))) {
            cb(ctx, true, bytes, ec->byte_len);
            return;
          }
        }
      }
    }
  }
  ibex_jsi_string_get_data(rt_, handleOf(str), ctx, cb);
}

void IbexRuntime::getStringData(
 const String& str,
 void* ctx,
 void (*cb)(void* ctx, bool ascii, const void* data, size_t num)) {
  const auto* pv = pointerOf(str);
  if (__builtin_expect(pv != nullptr, 1)) {
    uint64_t raw = pv->rawValue;
    if (__builtin_expect((raw & fast::kPtagMask) == fast::kPtagString, 1)) {
      const uint8_t* base = cageBase_;
      const uint8_t* cellRaw = base + static_cast<uint32_t>(raw);
      uint64_t hdr64;
      std::memcpy(&hdr64, cellRaw, sizeof(hdr64));
      uint32_t meta = static_cast<uint32_t>(hdr64);
      uint32_t len = static_cast<uint32_t>(hdr64 >> 32);
      const uint8_t* bytes = cellRaw + sizeof(fast::StringInlineCell);
      if (__builtin_expect(
              meta == (fast::kKindStringInline | fast::kFlagStrAscii), 1)) {
        cb(ctx, true, bytes, len);
        return;
      }
      if (meta == (fast::kKindStringInline | fast::kFlagTwoByte)) {
        cb(ctx, false, bytes, len);
        return;
      }
      if (meta == (fast::kKindStringSlice | fast::kFlagTwoByte)) {
        const auto* sl = reinterpret_cast<const fast::StringSliceCell*>(cellRaw);
        if (__builtin_expect(sl->parent != 0, 1)) {
          const uint8_t* pRaw = base + sl->parent;
          if (__builtin_expect(
                  reinterpret_cast<const fast::CellHeader*>(pRaw)->kind() ==
                      fast::kKindStringInline,
                  1)) {
            cb(ctx, false, pRaw + sizeof(fast::StringInlineCell) + sl->byte_offset, len);
            return;
          }
        }
      } else if (meta == fast::kKindStringSlice) {
        const auto* sl = reinterpret_cast<const fast::StringSliceCell*>(cellRaw);
        if (__builtin_expect(sl->parent != 0, 1)) {
          const uint8_t* pRaw = base + sl->parent;
          if (__builtin_expect(
                  reinterpret_cast<const fast::CellHeader*>(pRaw)->meta ==
                      (fast::kKindStringInline | fast::kFlagStrAscii),
                  1)) {
            cb(ctx, true, pRaw + sizeof(fast::StringInlineCell) + sl->byte_offset, len);
            return;
          }
        }
      }
    }
  }
  getStringDataSlow(str, pv, ctx, cb);
}

Value IbexRuntime::createValueFromJsonUtf8(const uint8_t* json, size_t length) {
  IbexJsiValue out{};
  IbexJsiError err{};
  uint32_t st = ibex_jsi_value_from_json_utf8(rt_, json, length, &out, &err);
  throwIfError(st, err);
  return fromOwnedCValue(out);
}

Object IbexRuntime::createObject() {
  if (uint32_t off = tryBumpPlainObject(*fv_->object_proto_ptr, fv_->default_obj_shape)) {
    return makeRaw<Object>(fast::kPtagObject | static_cast<uint64_t>(off));
  }
  uint64_t raw = 0;
  IbexJsiError err{};
  uint32_t st = ibex_jsi_fast_object_create(rt_, &raw, &err);
  throwIfError(st, err);
  return makeRaw<Object>(raw);
}

Object IbexRuntime::createObject(std::shared_ptr<HostObject> ho) {
  auto* box = new HostObjectBox{this, std::move(ho)};
  IbexJsiHandle h = 0;
  IbexJsiError err{};
  uint32_t st = ibex_jsi_host_object_create(
      rt_,
      box,
      &IbexRuntime::hostObjectGetTrampoline,
      &IbexRuntime::hostObjectSetTrampoline,
      &IbexRuntime::hostObjectKeysTrampoline,
      &destroyHostObjectBox,
      &h,
      &err);
  if (st != IBEX_JSI_OK) {
    delete box;
    throwIfError(st, err);
  }
  return makeExistingHandle<Object>(h);
}

std::shared_ptr<HostObject> IbexRuntime::getHostObject(const Object& obj) {
  void* raw = ibex_jsi_object_get_host_data(rt_, handleOf(obj));
  if (raw == nullptr) {
    throw JSINativeException("Object is not a HostObject");
  }
  return static_cast<HostObjectBox*>(raw)->hostObject;
}

HostFunctionType& IbexRuntime::getHostFunction(const Function& func) {
  void* raw = ibex_jsi_function_get_host_data(rt_, handleOf(func));
  if (raw == nullptr) {
    throw JSINativeException("Function is not a HostFunction");
  }
  return static_cast<HostFunctionBox*>(raw)->func;
}

Object IbexRuntime::createObjectWithPrototype(const Value& prototype) {
  uint64_t protoRaw = valueToRaw(prototype);
  if (__builtin_expect((protoRaw & fast::kPtagMask) == fast::kPtagObject, 1)) {
    uint32_t protoOff = static_cast<uint32_t>(protoRaw);
    uint32_t shape = 0;
    if (protoOff == *fv_->object_proto_ptr) {
      shape = fv_->default_obj_shape;
    } else if (
        protoOff == *fv_->cached_proto_ptr_ptr &&
        (*fv_->minor_gcs_ptr + *fv_->major_gcs_ptr) == *fv_->cached_proto_gc_ptr &&
        *fv_->proto_epoch_ptr == cachedProtoEpoch_) {
      shape = *fv_->cached_proto_shape_ptr;
    }
    if (__builtin_expect(shape != 0, 1)) {
      if (uint32_t off = tryBumpPlainObject(protoOff, shape)) {
        return makeRaw<Object>(fast::kPtagObject | static_cast<uint64_t>(off));
      }
    }
  }
  uint64_t raw = 0;
  IbexJsiError err{};
  uint32_t st = ibex_jsi_fast_object_create_with_proto(rt_, protoRaw, &raw, &err);
  throwIfError(st, err);
  cachedProtoEpoch_ = *fv_->proto_epoch_ptr;
  return makeRaw<Object>(raw);
}

bool IbexRuntime::hasNativeState(const Object& obj) {
  return ibex_jsi_fast_native_state_has_raw(rt_, readPointerRaw(obj));
}

std::shared_ptr<NativeState> IbexRuntime::getNativeState(const Object& obj) {
  void* raw = ibex_jsi_fast_native_state_get_raw(rt_, readPointerRaw(obj));
  if (raw == nullptr) {
    return nullptr;
  }
  return *static_cast<std::shared_ptr<NativeState>*>(raw);
}

void IbexRuntime::setNativeState(
 const Object& obj,
 std::shared_ptr<NativeState> state) {
  std::shared_ptr<NativeState>* box =
      state ? new std::shared_ptr<NativeState>(std::move(state)) : nullptr;
  IbexJsiError err{};
  uint32_t st = ibex_jsi_native_state_set(
      rt_,
      handleOf(obj),
      box,
      box != nullptr ? &destroyNativeStatePtr : nullptr,
      &err);
  if (st != IBEX_JSI_OK) {
    delete box;
    throwIfError(st, err);
  }
}

void IbexRuntime::setPrototypeOf(const Object& object, const Value& prototype) {
  IbexJsiError err{};
  uint32_t st = ibex_jsi_object_set_proto(
      rt_, handleOf(object), toBorrowedCValue(prototype), &err);
  throwIfError(st, err);
}

Value IbexRuntime::getPrototypeOf(const Object& object) {
  const auto* pv = pointerOf(object);
  if (__builtin_expect(pv != nullptr, 1)) {
    uint64_t raw = pv->rawValue;
    if (__builtin_expect((raw & fast::kPtagMask) == fast::kPtagObject, 1)) {
      const uint8_t* cellRaw = cageBase_ + static_cast<uint32_t>(raw);
      uint8_t kind = reinterpret_cast<const fast::CellHeader*>(cellRaw)->kind();
      uint32_t protoOff = 0;
      bool handled = true;
      if (kind == fast::kKindObject) {
        protoOff = reinterpret_cast<const fast::ObjectCell*>(cellRaw)->proto;
      } else if (kind == fast::kKindArray || kind == fast::kKindNativeFn ||
                 kind == fast::kKindPromise || kind == fast::kKindMap ||
                 kind == fast::kKindSet || kind == fast::kKindRegExp) {
        // ArrayCell, NativeFnCell, PromiseCell, CollectionCell, RegExpCell all store `proto` at offset 8.
        std::memcpy(&protoOff, cellRaw + 8, sizeof(protoOff));
      } else if (kind == fast::kKindArrayBuffer) {
        protoOff = reinterpret_cast<const fast::ArrayBufferCell*>(cellRaw)->proto;
      } else if (kind == fast::kKindTypedArray) {
        protoOff = reinterpret_cast<const fast::TypedArrayCell*>(cellRaw)->proto;
      } else {
        handled = false;
      }
      if (handled) {
        if (protoOff == 0) {
          return Value::null();
        }
        return Value(makeRaw<Object>(fast::kPtagObject | static_cast<uint64_t>(protoOff)));
      }
    }
  }
  IbexJsiValue out{};
  IbexJsiError err{};
  uint32_t st = ibex_jsi_object_get_proto(rt_, handleOf(object), &out, &err);
  throwIfError(st, err);
  return fromOwnedCValue(out);
}

bool IbexRuntime::strictEquals(const Symbol& a, const Symbol& b) const {
  const auto* pa = pointerOf(a);
  const auto* pb = pointerOf(b);
  if (__builtin_expect(pa != nullptr && pb != nullptr, 1)) {
    return pa->rawValue == pb->rawValue;
  }
  return false;
}

bool IbexRuntime::strictEquals(const BigInt& a, const BigInt& b) const {
  const auto* pa = pointerOf(a);
  const auto* pb = pointerOf(b);
  if (__builtin_expect(pa == nullptr || pb == nullptr, 0)) {
    return false;
  }
  uint64_t va = pa->rawValue;
  uint64_t vb = pb->rawValue;
  if (va == vb) {
    return true;
  }
  if ((va & fast::kPtagMask) == fast::kPtagBigInt &&
      (vb & fast::kPtagMask) == fast::kPtagBigInt) {
    const auto* ca =
        reinterpret_cast<const fast::BigIntCell*>(cageBase_ + static_cast<uint32_t>(va));
    const auto* cb =
        reinterpret_cast<const fast::BigIntCell*>(cageBase_ + static_cast<uint32_t>(vb));
    if (ca->header.aux() == 0 && cb->header.aux() == 0) {
      return ca->inline_i64 == cb->inline_i64;
    }
  }
  return ibex_jsi_strict_equals(rt_, pa->handle, pb->handle);
}

__attribute__((noinline)) bool IbexRuntime::strictEqualsStringSlow(
 const IbexPointerValue* pa,
 const IbexPointerValue* pb,
 uint64_t va,
 uint64_t vb) const {
  if (__builtin_expect(
          (va & fast::kPtagMask) == fast::kPtagString &&
              (vb & fast::kPtagMask) == fast::kPtagString,
          1)) {
    const uint8_t* base = cageBase_;
    const uint8_t* ra = base + static_cast<uint32_t>(va);
    const uint8_t* rb = base + static_cast<uint32_t>(vb);
    uint64_t ha64, hb64;
    std::memcpy(&ha64, ra, sizeof(ha64));
    std::memcpy(&hb64, rb, sizeof(hb64));
    if (static_cast<uint32_t>(ha64 >> 32) != static_cast<uint32_t>(hb64 >> 32)) {
      return false;
    }
    uint32_t ma = static_cast<uint32_t>(ha64);
    uint32_t mb = static_cast<uint32_t>(hb64);
    if (__builtin_expect(
            (ma & 0xffu) == fast::kKindStringInline &&
                (mb & 0xffu) == fast::kKindStringInline &&
                ((ma ^ mb) & fast::kFlagTwoByte) == 0,
            1)) {
      const auto* sa = reinterpret_cast<const fast::StringInlineCell*>(ra);
      const auto* sb = reinterpret_cast<const fast::StringInlineCell*>(rb);
      uint32_t blen = sa->byte_len;
      if (blen != sb->byte_len) {
        return false;
      }
      if (__builtin_expect(blen <= 32u, 1)) {
        return inlineBytesEqual32(
            ra + sizeof(fast::StringInlineCell),
            rb + sizeof(fast::StringInlineCell),
            blen);
      }
      if (sa->hash != 0 && sb->hash != 0 && sa->hash != sb->hash) {
        return false;
      }
      return std::memcmp(
                 ra + sizeof(fast::StringInlineCell),
                 rb + sizeof(fast::StringInlineCell),
                 blen) == 0;
    }
  }
  return ibex_jsi_strict_equals(rt_, pa->handle, pb->handle);
}

bool IbexRuntime::strictEquals(const String& a, const String& b) const {
  const auto* pa = pointerOf(a);
  const auto* pb = pointerOf(b);
  if (__builtin_expect(pa != nullptr && pb != nullptr, 1)) {
    uint64_t va = pa->rawValue;
    uint64_t vb = pb->rawValue;
    if (__builtin_expect(va == vb, 1)) {
      return true;
    }
    return strictEqualsStringSlow(pa, pb, va, vb);
  }
  return false;
}

bool IbexRuntime::strictEquals(const Object& a, const Object& b) const {
  const auto* pa = pointerOf(a);
  const auto* pb = pointerOf(b);
  if (__builtin_expect(pa != nullptr && pb != nullptr, 1)) {
    return pa->rawValue == pb->rawValue;
  }
  return false;
}

bool IbexRuntime::instanceOf(const Object& o, const Function& f) {
  uint64_t objRaw = readPointerRaw(o);
  uint64_t ctorRaw = readPointerRaw(f);
  uint32_t curEp = *fv_->proto_epoch_ptr;
  uint64_t curGc = *fv_->minor_gcs_ptr + *fv_->major_gcs_ptr;
  for (uint32_t i = 0; i < kInstanceOfCacheSize; ++i) {
    const InstanceOfCacheEntry& e = instanceOfCache_[i];
    if (e.ctorRaw == ctorRaw && e.epoch == curEp && e.gcGen == curGc &&
        e.rpropsOff != 0) {
      const uint8_t* base = cageBase_;
      const auto* rpropsObj =
          reinterpret_cast<const fast::ObjectCell*>(base + e.rpropsOff);
      if (rpropsObj->header.extra != e.rpropsShape) {
        break;
      }
      uint32_t sv = fast::readObjectSlotSv(base, rpropsObj, e.protoSlot);
      if ((sv & fast::kStagMask) != fast::kStagObject) {
        break;
      }
      uint32_t targetProtoOff = sv & ~fast::kStagMask;
      if (targetProtoOff == 0) {
        break;
      }
      if ((objRaw & fast::kPtagMask) != fast::kPtagObject) {
        return false;
      }
      uint32_t cur = static_cast<uint32_t>(objRaw);
      for (int step = 0; step < 64; ++step) {
        const uint8_t* cellRaw = base + cur;
        uint8_t k = reinterpret_cast<const fast::CellHeader*>(cellRaw)->kind();
        uint32_t next = 0;
        if (k == fast::kKindObject) {
          next = reinterpret_cast<const fast::ObjectCell*>(cellRaw)->proto;
        } else if (k == fast::kKindArray || k == fast::kKindNativeFn ||
                   k == fast::kKindPromise || k == fast::kKindMap ||
                   k == fast::kKindSet || k == fast::kKindRegExp) {
          std::memcpy(&next, cellRaw + 8, sizeof(next));
        } else if (k == fast::kKindArrayBuffer) {
          next = reinterpret_cast<const fast::ArrayBufferCell*>(cellRaw)->proto;
        } else if (k == fast::kKindTypedArray) {
          next = reinterpret_cast<const fast::TypedArrayCell*>(cellRaw)->proto;
        } else {
          break;
        }
        if (next == targetProtoOff) {
          return true;
        }
        if (next == 0) {
          return false;
        }
        cur = next;
      }
      break;
    }
  }
  bool res = false;
  uint32_t rpropsOff = 0;
  uint32_t rpropsShape = 0;
  uint32_t protoSlot = 0;
  uint32_t ep = 0;
  IbexJsiError err{};
  uint32_t st = ibex_jsi_fast_instance_of_raw(
      rt_, objRaw, ctorRaw, &res, &rpropsOff, &rpropsShape, &protoSlot, &ep, &err);
  throwIfError(st, err);
  if (rpropsOff != 0 && ep != 0) {
    uint64_t gcAfter = *fv_->minor_gcs_ptr + *fv_->major_gcs_ptr;
    uint32_t slot = instanceOfCacheNext_++ & (kInstanceOfCacheSize - 1u);
    for (uint32_t i = 0; i < kInstanceOfCacheSize; ++i) {
      if (instanceOfCache_[i].ctorRaw == ctorRaw) {
        slot = i;
        break;
      }
    }
    instanceOfCache_[slot] = {ctorRaw, rpropsOff, rpropsShape, protoSlot, ep, gcAfter};
  }
  return res;
}

void IbexRuntime::setExternalMemoryPressure(const Object& obj, size_t amount) {
  ibex_jsi_set_external_memory_pressure(rt_, handleOf(obj), amount);
}

Value IbexRuntime::createError(const String& msg) {
  return createErrorKind(IBEX_JSI_ERROR_ERROR, msg);
}

Value IbexRuntime::createEvalError(const String& msg) {
  return createErrorKind(IBEX_JSI_ERROR_EVAL, msg);
}

Value IbexRuntime::createRangeError(const String& msg) {
  return createErrorKind(IBEX_JSI_ERROR_RANGE, msg);
}

Value IbexRuntime::createReferenceError(const String& msg) {
  return createErrorKind(IBEX_JSI_ERROR_REFERENCE, msg);
}

Value IbexRuntime::createSyntaxError(const String& msg) {
  return createErrorKind(IBEX_JSI_ERROR_SYNTAX, msg);
}

Value IbexRuntime::createTypeError(const String& msg) {
  return createErrorKind(IBEX_JSI_ERROR_TYPE, msg);
}

Value IbexRuntime::createURIError(const String& msg) {
  return createErrorKind(IBEX_JSI_ERROR_URI, msg);
}

Value IbexRuntime::createErrorKind(uint32_t kind, const String& msg) {
  uint64_t outRaw = fast::kEtagUndefined;
  IbexJsiError err{};
  uint32_t st = ibex_jsi_fast_create_error_raw(
      rt_, kind, readPointerRaw(msg), &outRaw, &err);
  throwIfError(st, err);
  return fromRawValue(outRaw);
}

__attribute__((noinline)) IbexPointerValue* IbexRuntime::acquireHandleNodeCold() {
  pool_->drainRemoteDropsOnJsThread();
  if (pool_->isOwnerThread()) {
    if (pool_->ownerFree_ != nullptr) {
      IbexPointerValue* pv = pool_->ownerFree_;
      pool_->ownerFree_ = pv->nextFree;
      pv->nextFree = nullptr;
      pv->ownerRefs = 1;
      return pv;
    }
    return pool_->refillOwnerFree();
  }
  return pool_->takeSharedNode();
}

  // Transfers an already-pinned legacy FFI handle into a slab node and releases the HostRoot.
IbexPointerValue* IbexRuntime::wrapExistingHandle(IbexJsiHandle handle, uint32_t cachedAtom) {
  uint64_t raw = ibex_jsi_take_handle_raw(rt_, handle);
  IbexPointerValue* node = acquireHandleNodeNoGc();
  node->rawValue = raw;
  node->cachedAtom = cachedAtom;
  return node;
}

__attribute__((noinline)) Runtime::PointerValue* IbexRuntime::clonePtrSlow(IbexPointerValue* ipv) {
  IbexPointerValue* copy = acquireHandleNodeNoGc();
  copy->rawValue = ipv->rawValue;
  copy->cachedAtom = ipv->cachedAtom;
  return copy;
}

uint32_t IbexRuntime::ensureAtom(const IbexPointerValue* pv) {
  if (pv->cachedAtom != 0) {
    return pv->cachedAtom;
  }
  if (pv->rawValue == fast::kEtagUndefined || pv->handle == 0) {
    return 0;
  }
  uint32_t atom = ibex_jsi_handle_to_atom(rt_, pv->handle);
  if (atom != 0) {
    const_cast<IbexPointerValue*>(pv)->cachedAtom = atom;
  }
  return atom;
}

IbexJsiValue IbexRuntime::toOwnedCValue(const Value& v) {
  IbexJsiValue cv = toBorrowedCValue(v);
  if (cv.kind >= IBEX_JSI_SYMBOL && cv.kind <= IBEX_JSI_OBJECT && cv.data.handle != 0) {
    cv.data.handle = ibex_jsi_clone_handle(rt_, cv.data.handle);
  }
  return cv;
}

Value IbexRuntime::fromOwnedCValue(IbexJsiValue cv) {
  switch (cv.kind) {
    case IBEX_JSI_UNDEFINED:
      return Value::undefined();
    case IBEX_JSI_NULL:
      return Value::null();
    case IBEX_JSI_BOOL:
      return Value(cv.data.boolean);
    case IBEX_JSI_NUMBER:
      return Value(cv.data.number);
    case IBEX_JSI_SYMBOL:
      return Value(makeExistingHandle<Symbol>(cv.data.handle));
    case IBEX_JSI_BIGINT:
      return Value(makeExistingHandle<BigInt>(cv.data.handle));
    case IBEX_JSI_STRING:
      return Value(makeExistingHandle<String>(cv.data.handle));
    case IBEX_JSI_OBJECT:
      return Value(makeExistingHandle<Object>(cv.data.handle));
    case IBEX_JSI_GLOBAL:
      return Value(make<Object>(clonePtr(globalPv_)));
    default:
      return Value::undefined();
  }
}

__attribute__((noinline)) void IbexRuntime::throwErrorCold(uint32_t status, IbexJsiError& err) {
  if (status == IBEX_JSI_ERR_JS) {
    IbexJsiValue jsVal = err.js_error;
    err.js_error = IbexJsiValue{};
    ibex_jsi_error_free(&err);
    Value v = fromOwnedCValue(jsVal);
    if (jsErrorDepth_ >= 2) {
      throw JSError(std::move(v), "Exception while formatting JSError", "");
    }
    struct DepthGuard {
      uint32_t& depth;
      explicit DepthGuard(uint32_t& d) : depth(d) { ++depth; }
      ~DepthGuard() { --depth; }
    } guard(jsErrorDepth_);
    throw JSError(*this, std::move(v));
  }
  std::string msg;
  if (err.message != nullptr && err.message_len > 0) {
    msg.assign(err.message, err.message_len);
  } else {
    msg = "Ibex JSI native error";
  }
  ibex_jsi_error_free(&err);
  throw JSINativeException(std::move(msg));
}

__attribute__((noinline)) Value IbexRuntime::invokeHostFnWithArgs(
 HostFunctionBox* box,
 IbexRuntime* rt,
 const Value& cppThis,
 const IbexJsiValue* args,
 size_t arg_count) {
  if (__builtin_expect(arg_count <= 8, 1)) {
    union UninitValue {
      Value v;
      UninitValue() noexcept {}
      ~UninitValue() noexcept {}
    };
    UninitValue argBuf[8];
    auto* stackArgs = reinterpret_cast<Value*>(argBuf);
    struct StackArgsGuard {
      Value* ptr;
      size_t count;
      ~StackArgsGuard() {
        for (size_t i = count; i > 0; --i) {
          ptr[i - 1].~Value();
        }
      }
    } guard{stackArgs, 0};
    for (size_t i = 0; i < arg_count; ++i) {
      new (&stackArgs[i]) Value(rt->fromCallbackCValue(args[i]));
      guard.count = i + 1;
    }
    return box->func(*rt, cppThis, stackArgs, arg_count);
  }
  std::vector<Value> cppArgs;
  cppArgs.reserve(arg_count);
  for (size_t i = 0; i < arg_count; ++i) {
    cppArgs.push_back(rt->fromOwnedCValue(args[i]));
  }
  return box->func(*rt, cppThis, cppArgs.data(), cppArgs.size());
}

__attribute__((noinline)) Value IbexRuntime::invokeHostFnGeneral(
    HostFunctionBox* box,
    IbexRuntime* rt,
    IbexJsiValue this_val,
    const IbexJsiValue* args,
    size_t arg_count) {
  if (__builtin_expect(this_val.kind == IBEX_JSI_GLOBAL, 1)) {
    const Value& cppThis = rt->borrowedGlobalValue_;
    if (__builtin_expect(arg_count == 1, 1)) {
      if (__builtin_expect(args[0].kind == IBEX_JSI_NUMBER, 1)) {
        Value a0(args[0].data.number);
        return box->func(*rt, cppThis, &a0, 1);
      }
      Value a0 = rt->fromCallbackCValue(args[0]);
      return box->func(*rt, cppThis, &a0, 1);
    }
    if (__builtin_expect(arg_count == 2, 1)) {
      if (__builtin_expect(
              args[0].kind == IBEX_JSI_NUMBER && args[1].kind == IBEX_JSI_NUMBER, 1)) {
        Value stackArgs[2] = {Value(args[0].data.number), Value(args[1].data.number)};
        return box->func(*rt, cppThis, stackArgs, 2);
      }
      Value stackArgs[2] = {
          rt->fromCallbackCValue(args[0]),
          rt->fromCallbackCValue(args[1]),
      };
      return box->func(*rt, cppThis, stackArgs, 2);
    }
    return invokeHostFnWithArgs(box, rt, cppThis, args, arg_count);
  }
  Value cppThis = rt->fromCallbackCValue(this_val);
  return invokeHostFnWithArgs(box, rt, cppThis, args, arg_count);
}

void IbexRuntime::hostFunctionCallTrampoline(
 void* user_data,
 IbexJsiValue this_val,
 const IbexJsiValue* args,
 size_t arg_count,
 IbexJsiValue* out_result,
 IbexJsiError* out_err) {
  auto* box = static_cast<HostFunctionBox*>(user_data);
  IbexRuntime* rt = box->runtime;
  try {
    Value res = __builtin_expect(this_val.kind == IBEX_JSI_GLOBAL && arg_count == 0, 1)
        ? box->func(*rt, rt->borrowedGlobalValue_, nullptr, 0)
        : invokeHostFnGeneral(box, rt, this_val, args, arg_count);
    *out_result = rt->toReturnCValue(res);
  } catch (const JSError& e) {
    ibex_jsi_error_set_js(out_err, rt->toOwnedCValue(e.value()));
  } catch (const std::exception& e) {
    std::string msg = std::string("Exception in HostFunction: ") + e.what();
    ibex_jsi_error_set_native(out_err, msg.data(), msg.size());
  } catch (...) {
    static constexpr const char kUnknown[] =
        "Exception in HostFunction: <unknown>";
    ibex_jsi_error_set_native(out_err, kUnknown, sizeof(kUnknown) - 1);
  }
}

void IbexRuntime::hostObjectGetTrampoline(
 void* user_data,
 IbexJsiHandle prop_name,
 uint32_t prop_atom,
 IbexJsiValue* out_result,
 IbexJsiError* out_err) {
  auto* box = static_cast<HostObjectBox*>(user_data);
  IbexRuntime* rt = box->runtime;
  try {
    IbexPointerValue propPv(IbexPointerValue::BorrowedAtomTag{}, prop_atom);
    PropNameID prop = __builtin_expect(prop_atom != 0, 1)
        ? make<PropNameID>(&propPv)
        : rt->makeExistingHandle<PropNameID>(prop_name);
    Value res = box->hostObject->get(*rt, prop);
    *out_result = rt->toReturnCValue(res);
  } catch (const JSError& e) {
    ibex_jsi_error_set_js(out_err, rt->toOwnedCValue(e.value()));
  } catch (const std::exception& e) {
    std::string msg = std::string("Exception in HostObject::get: ") + e.what();
    ibex_jsi_error_set_native(out_err, msg.data(), msg.size());
  } catch (...) {
    static constexpr const char kUnknown[] =
        "Exception in HostObject::get: <unknown>";
    ibex_jsi_error_set_native(out_err, kUnknown, sizeof(kUnknown) - 1);
  }
}

void IbexRuntime::hostObjectSetTrampoline(
 void* user_data,
 IbexJsiHandle prop_name,
 uint32_t prop_atom,
 IbexJsiValue value,
 IbexJsiError* out_err) {
  auto* box = static_cast<HostObjectBox*>(user_data);
  IbexRuntime* rt = box->runtime;
  try {
    IbexPointerValue propPv(IbexPointerValue::BorrowedAtomTag{}, prop_atom);
    PropNameID prop = __builtin_expect(prop_atom != 0, 1)
        ? make<PropNameID>(&propPv)
        : rt->makeExistingHandle<PropNameID>(prop_name);
    if (__builtin_expect(value.kind == IBEX_JSI_NUMBER, 1)) {
      Value cppVal(value.data.number);
      box->hostObject->set(*rt, prop, cppVal);
    } else {
      Value cppVal = rt->fromCallbackCValue(value);
      box->hostObject->set(*rt, prop, cppVal);
    }
  } catch (const JSError& e) {
    ibex_jsi_error_set_js(out_err, rt->toOwnedCValue(e.value()));
  } catch (const std::exception& e) {
    std::string msg = std::string("Exception in HostObject::set: ") + e.what();
    ibex_jsi_error_set_native(out_err, msg.data(), msg.size());
  } catch (...) {
    static constexpr const char kUnknown[] =
        "Exception in HostObject::set: <unknown>";
    ibex_jsi_error_set_native(out_err, kUnknown, sizeof(kUnknown) - 1);
  }
}

void IbexRuntime::hostObjectKeysTrampoline(
 void* user_data,
 void* list_ctx,
 IbexJsiHandlePushFn push_handle,
 IbexJsiError* out_err) {
  auto* box = static_cast<HostObjectBox*>(user_data);
  IbexRuntime* rt = box->runtime;
  try {
    std::vector<PropNameID> names = box->hostObject->getPropertyNames(*rt);
    for (const auto& name : names) {
      const auto* np = pointerOf(name);
      if (np == nullptr) {
        continue;
      }
      IbexJsiHandle h = np->rawValue != fast::kEtagUndefined
          ? ibex_jsi_clone_handle(rt->rt_, np->handle)
          : ibex_jsi_atom_to_handle(rt->rt_, np->cachedAtom);
      if (h != 0) {
        push_handle(list_ctx, h);
      }
    }
  } catch (const JSError& e) {
    ibex_jsi_error_set_js(out_err, rt->toOwnedCValue(e.value()));
  } catch (const std::exception& e) {
    std::string msg =
        std::string("Exception in HostObject::getPropertyNames: ") + e.what();
    ibex_jsi_error_set_native(out_err, msg.data(), msg.size());
  } catch (...) {
    static constexpr const char kUnknown[] =
        "Exception in HostObject::getPropertyNames: <unknown>";
    ibex_jsi_error_set_native(out_err, kUnknown, sizeof(kUnknown) - 1);
  }
}

} // namespace detail

std::unique_ptr<facebook::jsi::Runtime> makeIbexRuntime(
    const IbexRuntimeConfig& config) {
  return std::make_unique<detail::IbexRuntime>(config);
}

void bindIbexRuntimeToCurrentThread(facebook::jsi::Runtime& runtime) noexcept {
  if (auto* icast = runtime.castInterface(detail::IbexRuntime::kIbexRuntimeUuid)) {
    static_cast<detail::IbexRuntime*>(icast)->bindOwnerThreadOnce();
  }
}

} // namespace facebook::ibex
