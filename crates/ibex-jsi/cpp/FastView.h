#pragma once

#include "ibex_jsi.h"
#include <cmath>
#include <cstddef>
#include <cstdint>
#include <cstring>

#if defined(__ARM_NEON)
#include <arm_neon.h>
#endif

namespace facebook::ibex::fast {

// 64-bit NaN-boxed Value constants (verified by compile-time assertions in crates/ibex-jsi/src/fast.rs).
static constexpr uint64_t kCanonicalNanBits = 0x7ff8000000000000ULL;
static constexpr uint64_t kFirstTagBits     = 0xfff9000000000000ULL;
static constexpr uint64_t kEtagEmpty        = 0xfff9000000000000ULL;
static constexpr uint64_t kEtagUndefined    = 0xfff9800000000000ULL;
static constexpr uint64_t kEtagNull         = 0xfffa000000000000ULL;
static constexpr uint64_t kEtagBool         = 0xfffa800000000000ULL;
static constexpr uint64_t kEtagSymbol       = 0xfffb000000000000ULL;
static constexpr uint64_t kEtagMask         = 0xffff800000000000ULL;
static constexpr uint64_t kPtagString       = 0xfffc000000000000ULL;
static constexpr uint64_t kPtagBigInt       = 0xfffd000000000000ULL;
static constexpr uint64_t kPtagObject       = 0xfffe000000000000ULL;
static constexpr uint64_t kPtagCell         = 0xffff000000000000ULL;
static constexpr uint64_t kPtagMask         = 0xffff000000000000ULL;
static constexpr uint64_t kFirstPtrBits     = kPtagString;

// 32-bit SmallValue constants.
static constexpr uint32_t kStagMask         = 0x7u;
static constexpr uint32_t kStagObject       = 0u;
static constexpr uint32_t kStagString       = 1u;
static constexpr uint32_t kStagBigInt       = 2u;
static constexpr uint32_t kStagBoxedDouble  = 3u;
static constexpr uint32_t kStagSmi          = 4u;
static constexpr uint32_t kStagCell         = 5u;
static constexpr uint32_t kStagSymOrCap     = 6u;
static constexpr uint32_t kStagImmediate    = 7u;

static constexpr uint32_t kSvEmpty          = 0x07u;
static constexpr uint32_t kSvUndefined      = 0x0fu;
static constexpr uint32_t kSvNull           = 0x17u;
static constexpr uint32_t kSvFalse          = 0x1fu;
static constexpr uint32_t kSvTrue           = 0x27u;

static constexpr int32_t kSmiMin            = -268435456;
static constexpr int32_t kSmiMax            = 268435455;

// CellKind constants.
static constexpr uint8_t kKindBoxedDouble   = 1;
static constexpr uint8_t kKindObject        = 2;
static constexpr uint8_t kKindSmallValArray = 3;
static constexpr uint8_t kKindDoubleArray   = 4;
static constexpr uint8_t kKindArray         = 5;
static constexpr uint8_t kKindStringInline  = 6;
static constexpr uint8_t kKindStringExternal = 7;
static constexpr uint8_t kKindClosure       = 8;
static constexpr uint8_t kKindNativeFn      = 10;
static constexpr uint8_t kKindArrayBuffer   = 11;
static constexpr uint8_t kKindTypedArray    = 12;
static constexpr uint8_t kKindBigInt        = 14;
static constexpr uint8_t kKindPromise       = 15;
static constexpr uint8_t kKindMap           = 16;
static constexpr uint8_t kKindSet           = 17;
static constexpr uint8_t kKindRegExp        = 20;
static constexpr uint8_t kKindProxy         = 21;
static constexpr uint8_t kKindWeakRef       = 22;
static constexpr uint8_t kKindStringSlice   = 23;

static constexpr uint16_t kElemPackedDouble = 0;
static constexpr uint16_t kElemPackedValues = 1;
static constexpr uint16_t kElemHoleyValues  = 2;

static constexpr uint32_t kFlagFrozen       = 1u << 9;
static constexpr uint32_t kFlagStrAscii     = 1u << 9;
static constexpr uint32_t kFlagTwoByte      = 1u << 10;
static constexpr uint32_t kFlagProxyHost    = 1u << 12;
static constexpr uint32_t kFlagHostArena    = 1u << 12;
static constexpr uint32_t kFlagAbResizable  = 1u << 13;
static constexpr uint32_t kFlagAbShared     = 1u << 15;
static constexpr uint32_t kFlagTaAutoLen    = 1u << 15;

static constexpr uint32_t kEptKindString    = 1u;
static constexpr uint32_t kEptKindBuffer    = 2u;
static constexpr uint32_t kEptKindBufferRo  = 4u;
static constexpr uint32_t kEptArenaBit      = 0x80000000u;
static constexpr uint32_t kEptIndexMask     = 0x007fffffu;
static constexpr uint32_t kEptGenShift      = 23u;
static constexpr uint32_t kEptGenMask       = 0xffu;

static constexpr uint32_t kBuiltinInvokeHostCap        = 7u;
static constexpr uint32_t kBuiltinInvokeExternalNative = 459u;

struct CellHeader {
  uint32_t meta;
  uint32_t extra;

  __attribute__((always_inline)) uint8_t kind() const noexcept {
    return static_cast<uint8_t>(meta & 0xffu);
  }
  __attribute__((always_inline)) uint32_t flags() const noexcept {
    return meta & 0xff00u;
  }
  __attribute__((always_inline)) uint16_t aux() const noexcept {
    return static_cast<uint16_t>(meta >> 16);
  }
};

struct ObjectCell {
  CellHeader header;
  uint32_t overflow;
  uint32_t proto;
};

struct SmallValueArrayCell {
  CellHeader header; // extra = cap
  uint32_t len;
  uint32_t pad;
};

struct DoubleArrayCell {
  CellHeader header; // extra = cap
  uint32_t len;
  uint32_t pad;
};

struct ArrayCell {
  CellHeader header; // aux = ElementsKind, extra = length
  uint32_t proto;
  uint32_t storage;
  uint32_t props;
  uint32_t shape_id;
};

struct StringInlineCell {
  CellHeader header; // flags & kFlagTwoByte, extra = utf16_len
  uint32_t hash;
  uint32_t byte_len;
};

struct StringExternalCell {
  CellHeader header; // flags & kFlagTwoByte, extra = utf16_len
  uint32_t hash;
  uint32_t ext_id;
  uint32_t ept_handle;
  uint32_t ept_pad;
  uint32_t byte_len;
  uint32_t pad;
};

struct StringSliceCell {
  CellHeader header; // flags & kFlagTwoByte, extra = utf16_len
  uint32_t hash;
  uint32_t byte_offset;
  uint32_t byte_len;
  uint32_t parent;
};

struct CollectionCell {
  CellHeader header;
  uint32_t proto;
  uint32_t entries;
  uint32_t props;
  uint32_t reserved;
  uint32_t hash_table;
  uint32_t pad;
};

struct PromiseCell {
  CellHeader header;
  uint32_t proto;
  uint32_t result;
  uint32_t reactions;
  uint32_t props;
};

struct WeakRefCell {
  CellHeader header;
  uint32_t proto;
  uint32_t target;
  uint32_t props;
  uint32_t pad;
};

struct ArrayBufferCell {
  CellHeader header; // extra = byte_len
  uint32_t ext_id;
  uint32_t proto;
  uint32_t ept_handle;
  uint32_t ept_pad;
  uint32_t props;
  uint32_t pad;
};

struct TypedArrayCell {
  CellHeader header; // aux = TypedArrayKind, extra = elem_len
  uint32_t buffer;
  uint32_t byte_offset;
  uint32_t byte_len;
  uint32_t proto;
  uint32_t ept_handle;
  uint32_t ept_pad;
  uint32_t props;
  uint32_t pad;
};

struct NativeFnCell {
  CellHeader header; // aux = gen_tag/arity, extra = builtin_id
  uint32_t proto;
  uint32_t bound_cap;
  uint32_t props;
  uint32_t name_str;
};

struct ProxyCell {
  CellHeader header; // aux = is_callable, extra = revoked
  uint32_t target;
  uint32_t handler;
};

struct FastNativeStateEntry {
  void* ptr;
  uint16_t gen_tag;
  uint8_t _pad[6];
};

struct BigIntCell {
  CellHeader header; // aux = 0 for inline i64
  int64_t inline_i64;
  uint32_t ept_handle;
  uint32_t ept_pad;
};

struct EptEntry {
  uint8_t* ptr;
  uint32_t byte_len;
  uint32_t tag_flags;
};

// Compile-time layout assertions mirrored verbatim in `crates/ibex-jsi/src/fast.rs`.
static_assert(sizeof(CellHeader) == 8, "CellHeader size mismatch");
static_assert(offsetof(CellHeader, meta) == 0, "CellHeader::meta offset mismatch");
static_assert(offsetof(CellHeader, extra) == 4, "CellHeader::extra offset mismatch");

static_assert(sizeof(ObjectCell) == 16, "ObjectCell size mismatch");
static_assert(offsetof(ObjectCell, overflow) == 8, "ObjectCell::overflow offset mismatch");
static_assert(offsetof(ObjectCell, proto) == 12, "ObjectCell::proto offset mismatch");

static_assert(sizeof(SmallValueArrayCell) == 16, "SmallValueArrayCell size mismatch");
static_assert(offsetof(SmallValueArrayCell, len) == 8, "SmallValueArrayCell::len offset mismatch");

static_assert(sizeof(DoubleArrayCell) == 16, "DoubleArrayCell size mismatch");
static_assert(offsetof(DoubleArrayCell, len) == 8, "DoubleArrayCell::len offset mismatch");

static_assert(sizeof(ArrayCell) == 24, "ArrayCell size mismatch");
static_assert(offsetof(ArrayCell, proto) == 8, "ArrayCell::proto offset mismatch");
static_assert(offsetof(ArrayCell, storage) == 12, "ArrayCell::storage offset mismatch");
static_assert(offsetof(ArrayCell, props) == 16, "ArrayCell::props offset mismatch");
static_assert(offsetof(ArrayCell, shape_id) == 20, "ArrayCell::shape_id offset mismatch");

static_assert(sizeof(StringInlineCell) == 16, "StringInlineCell size mismatch");
static_assert(offsetof(StringInlineCell, hash) == 8, "StringInlineCell::hash offset mismatch");
static_assert(offsetof(StringInlineCell, byte_len) == 12, "StringInlineCell::byte_len offset mismatch");

static_assert(sizeof(StringExternalCell) == 32, "StringExternalCell size mismatch");
static_assert(offsetof(StringExternalCell, hash) == 8, "StringExternalCell::hash offset mismatch");
static_assert(offsetof(StringExternalCell, ext_id) == 12, "StringExternalCell::ext_id offset mismatch");
static_assert(offsetof(StringExternalCell, ept_handle) == 16, "StringExternalCell::ept_handle offset mismatch");
static_assert(offsetof(StringExternalCell, byte_len) == 24, "StringExternalCell::byte_len offset mismatch");

static_assert(sizeof(StringSliceCell) == 24, "StringSliceCell size mismatch");
static_assert(offsetof(StringSliceCell, hash) == 8, "StringSliceCell::hash offset mismatch");
static_assert(offsetof(StringSliceCell, byte_offset) == 12, "StringSliceCell::byte_offset offset mismatch");
static_assert(offsetof(StringSliceCell, byte_len) == 16, "StringSliceCell::byte_len offset mismatch");
static_assert(offsetof(StringSliceCell, parent) == 20, "StringSliceCell::parent offset mismatch");

static_assert(sizeof(CollectionCell) == 32, "CollectionCell size mismatch");
static_assert(offsetof(CollectionCell, proto) == 8, "CollectionCell::proto offset mismatch");
static_assert(offsetof(CollectionCell, entries) == 12, "CollectionCell::entries offset mismatch");
static_assert(offsetof(CollectionCell, props) == 16, "CollectionCell::props offset mismatch");
static_assert(offsetof(CollectionCell, hash_table) == 24, "CollectionCell::hash_table offset mismatch");

static_assert(sizeof(PromiseCell) == 24, "PromiseCell size mismatch");
static_assert(offsetof(PromiseCell, proto) == 8, "PromiseCell::proto offset mismatch");
static_assert(offsetof(PromiseCell, result) == 12, "PromiseCell::result offset mismatch");
static_assert(offsetof(PromiseCell, reactions) == 16, "PromiseCell::reactions offset mismatch");
static_assert(offsetof(PromiseCell, props) == 20, "PromiseCell::props offset mismatch");

static_assert(sizeof(WeakRefCell) == 24, "WeakRefCell size mismatch");
static_assert(offsetof(WeakRefCell, proto) == 8, "WeakRefCell::proto offset mismatch");
static_assert(offsetof(WeakRefCell, target) == 12, "WeakRefCell::target offset mismatch");
static_assert(offsetof(WeakRefCell, props) == 16, "WeakRefCell::props offset mismatch");

static_assert(sizeof(ArrayBufferCell) == 32, "ArrayBufferCell size mismatch");
static_assert(offsetof(ArrayBufferCell, ext_id) == 8, "ArrayBufferCell::ext_id offset mismatch");
static_assert(offsetof(ArrayBufferCell, proto) == 12, "ArrayBufferCell::proto offset mismatch");
static_assert(offsetof(ArrayBufferCell, ept_handle) == 16, "ArrayBufferCell::ept_handle offset mismatch");
static_assert(offsetof(ArrayBufferCell, props) == 24, "ArrayBufferCell::props offset mismatch");

static_assert(sizeof(TypedArrayCell) == 40, "TypedArrayCell size mismatch");
static_assert(offsetof(TypedArrayCell, buffer) == 8, "TypedArrayCell::buffer offset mismatch");
static_assert(offsetof(TypedArrayCell, byte_offset) == 12, "TypedArrayCell::byte_offset offset mismatch");
static_assert(offsetof(TypedArrayCell, byte_len) == 16, "TypedArrayCell::byte_len offset mismatch");
static_assert(offsetof(TypedArrayCell, proto) == 20, "TypedArrayCell::proto offset mismatch");
static_assert(offsetof(TypedArrayCell, ept_handle) == 24, "TypedArrayCell::ept_handle offset mismatch");
static_assert(offsetof(TypedArrayCell, props) == 32, "TypedArrayCell::props offset mismatch");

static_assert(sizeof(NativeFnCell) == 24, "NativeFnCell size mismatch");
static_assert(offsetof(NativeFnCell, proto) == 8, "NativeFnCell::proto offset mismatch");
static_assert(offsetof(NativeFnCell, bound_cap) == 12, "NativeFnCell::bound_cap offset mismatch");
static_assert(offsetof(NativeFnCell, props) == 16, "NativeFnCell::props offset mismatch");
static_assert(offsetof(NativeFnCell, name_str) == 20, "NativeFnCell::name_str offset mismatch");

static_assert(sizeof(ProxyCell) == 16, "ProxyCell size mismatch");
static_assert(offsetof(ProxyCell, target) == 8, "ProxyCell::target offset mismatch");
static_assert(offsetof(ProxyCell, handler) == 12, "ProxyCell::handler offset mismatch");

static_assert(sizeof(FastNativeStateEntry) == sizeof(void*) + 8, "FastNativeStateEntry size mismatch");
static_assert(offsetof(FastNativeStateEntry, ptr) == 0, "FastNativeStateEntry::ptr offset mismatch");
static_assert(offsetof(FastNativeStateEntry, gen_tag) == sizeof(void*), "FastNativeStateEntry::gen_tag offset mismatch");

static_assert(sizeof(BigIntCell) == 24, "BigIntCell size mismatch");
static_assert(offsetof(BigIntCell, inline_i64) == 8, "BigIntCell::inline_i64 offset mismatch");
static_assert(offsetof(BigIntCell, ept_handle) == 16, "BigIntCell::ept_handle offset mismatch");

static_assert(sizeof(EptEntry) == sizeof(void*) + 8, "EptEntry size mismatch");
static_assert(offsetof(EptEntry, ptr) == 0, "EptEntry::ptr offset mismatch");
static_assert(offsetof(EptEntry, byte_len) == sizeof(void*), "EptEntry::byte_len offset mismatch");
static_assert(offsetof(EptEntry, tag_flags) == sizeof(void*) + 4, "EptEntry::tag_flags offset mismatch");

static constexpr size_t kPtr = sizeof(void*);
static_assert(sizeof(IbexJsiFastView) == 35 * kPtr + 16, "IbexJsiFastView size mismatch");
static_assert(offsetof(IbexJsiFastView, host_roots_ptr) == 0 * kPtr);
static_assert(offsetof(IbexJsiFastView, host_roots_len) == 1 * kPtr);
static_assert(offsetof(IbexJsiFastView, host_root_stride) == 2 * kPtr);
static_assert(offsetof(IbexJsiFastView, host_root_val_offset) == 3 * kPtr);
static_assert(offsetof(IbexJsiFastView, cage_base_ptr) == 4 * kPtr);
static_assert(offsetof(IbexJsiFastView, nursery_start_ptr) == 5 * kPtr);
static_assert(offsetof(IbexJsiFastView, nursery_end_ptr) == 6 * kPtr);
static_assert(offsetof(IbexJsiFastView, nursery_ptr_ptr) == 7 * kPtr);
static_assert(offsetof(IbexJsiFastView, heap_nursery_ptr_ptr) == 8 * kPtr);
static_assert(offsetof(IbexJsiFastView, state_nursery_end_ptr) == 9 * kPtr);
static_assert(offsetof(IbexJsiFastView, gc_stress_ptr) == 10 * kPtr);
static_assert(offsetof(IbexJsiFastView, object_proto_ptr) == 11 * kPtr);
static_assert(offsetof(IbexJsiFastView, array_proto_ptr) == 12 * kPtr);
static_assert(offsetof(IbexJsiFastView, promise_proto_ptr) == 13 * kPtr);
static_assert(offsetof(IbexJsiFastView, proto_epoch_ptr) == 14 * kPtr);
static_assert(offsetof(IbexJsiFastView, cached_proto_ptr_ptr) == 15 * kPtr);
static_assert(offsetof(IbexJsiFastView, cached_proto_shape_ptr) == 16 * kPtr);
static_assert(offsetof(IbexJsiFastView, cached_proto_gc_ptr) == 17 * kPtr);
static_assert(offsetof(IbexJsiFastView, minor_gcs_ptr) == 18 * kPtr);
static_assert(offsetof(IbexJsiFastView, major_gcs_ptr) == 19 * kPtr);
static_assert(offsetof(IbexJsiFastView, ept_entries_ptr) == 20 * kPtr);
static_assert(offsetof(IbexJsiFastView, ept_len_ptr) == 21 * kPtr);
static_assert(offsetof(IbexJsiFastView, c_microtasks_len_ptr) == 22 * kPtr);
static_assert(offsetof(IbexJsiFastView, rust_microtasks_len_ptr) == 23 * kPtr);
static_assert(offsetof(IbexJsiFastView, global_obj_ptr) == 24 * kPtr);
static_assert(offsetof(IbexJsiFastView, active_vm_ptr) == 25 * kPtr);
static_assert(offsetof(IbexJsiFastView, cb_depth_ptr) == 26 * kPtr);
static_assert(offsetof(IbexJsiFastView, heap_oom_ptr) == 27 * kPtr);
static_assert(offsetof(IbexJsiFastView, heap_corrupt_ptr) == 28 * kPtr);
static_assert(offsetof(IbexJsiFastView, atoms_oom_ptr) == 29 * kPtr);
static_assert(offsetof(IbexJsiFastView, remembered_overflow_ptr) == 30 * kPtr);
static_assert(offsetof(IbexJsiFastView, uint8_array_proto_ptr) == 31 * kPtr);
static_assert(offsetof(IbexJsiFastView, native_state_slots_ptr) == 32 * kPtr);
static_assert(offsetof(IbexJsiFastView, native_state_slots_len_ptr) == 33 * kPtr);
static_assert(offsetof(IbexJsiFastView, fallback_native_state_count_ptr) == 34 * kPtr);
static_assert(offsetof(IbexJsiFastView, default_obj_shape) == 35 * kPtr + 0);
static_assert(offsetof(IbexJsiFastView, then_encoded_atom) == 35 * kPtr + 4);
static_assert(offsetof(IbexJsiFastView, global_slot_idx) == 35 * kPtr + 8);
static_assert(offsetof(IbexJsiFastView, _pad) == 35 * kPtr + 12);

static constexpr size_t kHostRootStride = 24u;

__attribute__((always_inline)) inline uint64_t readSlotRaw(
    const IbexJsiFastView* fv,
    uint32_t slotByteOff) noexcept {
  return *reinterpret_cast<const uint64_t*>(
      fv->host_roots_ptr + static_cast<size_t>(slotByteOff));
}

__attribute__((always_inline)) inline void writeSlotRaw(
    const IbexJsiFastView* fv,
    uint32_t slotByteOff,
    uint64_t raw) noexcept {
  *reinterpret_cast<uint64_t*>(
      fv->host_roots_ptr + static_cast<size_t>(slotByteOff)) = raw;
}

__attribute__((always_inline)) inline uint8_t* cageBase(
    const IbexJsiFastView* fv) noexcept {
  return *fv->cage_base_ptr;
}

__attribute__((always_inline)) inline bool isNurseryPtr(
    const IbexJsiFastView* fv,
    uint32_t off) noexcept {
  return off >= *fv->nursery_start_ptr && off < *fv->nursery_end_ptr;
}

__attribute__((always_inline)) inline uint64_t packDoubleRaw(double d) noexcept {
  if (std::isnan(d)) {
    return kCanonicalNanBits;
  }
  uint64_t bits;
  std::memcpy(&bits, &d, sizeof(bits));
  return bits;
}

__attribute__((always_inline)) inline bool tryPackDoubleSmi(
    double d,
    uint32_t& outSv) noexcept {
  if (!(d >= static_cast<double>(kSmiMin) && d <= static_cast<double>(kSmiMax))) {
    return false;
  }
  int32_t i = static_cast<int32_t>(d);
  if (static_cast<double>(i) == d) {
    // Reject -0.0 (must stay boxed double so Object.is(-0, 0) stays false).
    if (i == 0 && std::signbit(d)) {
      return false;
    }
    outSv = (static_cast<uint32_t>(i) << 3) | kStagSmi;
    return true;
  }
  return false;
}

__attribute__((always_inline)) inline bool tryPackRawToSmallValue(
    uint64_t raw,
    uint32_t& outSv) noexcept {
  if (raw < kFirstTagBits) {
    double d;
    std::memcpy(&d, &raw, sizeof(d));
    return tryPackDoubleSmi(d, outSv);
  }
  uint64_t ptag = raw & kPtagMask;
  if (ptag == kPtagObject) {
    outSv = static_cast<uint32_t>(raw) | kStagObject;
    return true;
  }
  if (ptag == kPtagString) {
    outSv = static_cast<uint32_t>(raw) | kStagString;
    return true;
  }
  if (ptag == kPtagBigInt) {
    outSv = static_cast<uint32_t>(raw) | kStagBigInt;
    return true;
  }
  if (raw == kEtagUndefined) {
    outSv = kSvUndefined;
    return true;
  }
  if (raw == kEtagNull) {
    outSv = kSvNull;
    return true;
  }
  if ((raw & kEtagMask) == kEtagBool) {
    outSv = (raw & 1u) ? kSvTrue : kSvFalse;
    return true;
  }
  if ((raw & kEtagMask) == kEtagSymbol) {
    uint32_t symId = static_cast<uint32_t>(raw);
    if (symId <= 268435455u) {
      outSv = (symId << 4) | kStagSymOrCap;
      return true;
    }
  }
  return false;
}

__attribute__((always_inline)) inline uint64_t unpackSmallValue(
    const uint8_t* base,
    uint32_t sv) noexcept {
  uint32_t tag = sv & kStagMask;
  switch (tag) {
    case kStagObject:
      return kPtagObject | static_cast<uint64_t>(sv & ~kStagMask);
    case kStagString:
      return kPtagString | static_cast<uint64_t>(sv & ~kStagMask);
    case kStagBigInt:
      return kPtagBigInt | static_cast<uint64_t>(sv & ~kStagMask);
    case kStagBoxedDouble: {
      double d;
      std::memcpy(&d, base + (sv & ~kStagMask) + 8, sizeof(d));
      return packDoubleRaw(d);
    }
    case kStagSmi: {
      double d = static_cast<double>(static_cast<int32_t>(sv) >> 3);
      uint64_t bits;
      std::memcpy(&bits, &d, sizeof(bits));
      return bits;
    }
    case kStagCell:
      return kPtagCell | static_cast<uint64_t>(sv & ~kStagMask);
    case kStagSymOrCap: {
      uint32_t id = sv >> 4;
      if ((sv & 0x8u) == 0) {
        return kEtagSymbol | static_cast<uint64_t>(id);
      }
      return kEtagUndefined;
    }
    default:
      switch (sv >> 3) {
        case 0:
          return kEtagEmpty;
        case 1:
          return kEtagUndefined;
        case 2:
          return kEtagNull;
        case 3:
          return kEtagBool;
        default:
          return kEtagBool | 1ULL;
      }
  }
}

__attribute__((always_inline)) inline bool isAsciiBytes(
    const uint8_t* data,
    size_t len) noexcept {
  size_t i = 0;
#if defined(__ARM_NEON) && defined(__aarch64__)
  if (len >= 16) {
    for (; i + 64 <= len; i += 64) {
      uint8x16_t v0 = vld1q_u8(data + i);
      uint8x16_t v1 = vld1q_u8(data + i + 16);
      uint8x16_t v2 = vld1q_u8(data + i + 32);
      uint8x16_t v3 = vld1q_u8(data + i + 48);
      uint8x16_t acc = vorrq_u8(vorrq_u8(v0, v1), vorrq_u8(v2, v3));
      if (__builtin_expect(vmaxvq_u8(acc) >= 0x80u, 0)) {
        return false;
      }
    }
    for (; i + 16 <= len; i += 16) {
      uint8x16_t v = vld1q_u8(data + i);
      if (__builtin_expect(vmaxvq_u8(v) >= 0x80u, 0)) {
        return false;
      }
    }
  }
#endif
  for (; i + 8 <= len; i += 8) {
    uint64_t w;
    std::memcpy(&w, data + i, sizeof(w));
    if (__builtin_expect((w & 0x8080808080808080ULL) != 0, 0)) {
      return false;
    }
  }
  uint8_t acc = 0;
  for (; i < len; ++i) {
    acc |= data[i];
  }
  return (acc & 0x80u) == 0;
}

__attribute__((always_inline)) inline const EptEntry* resolveGcEptBufferDirect(
    uint8_t* const* eptEntriesPtr,
    const uint32_t* eptLenPtr,
    uint32_t eptHandle,
    bool allowRo) noexcept {
  if (__builtin_expect(eptHandle == 0 || (eptHandle & kEptArenaBit) != 0, 0)) {
    return nullptr;
  }
  uint32_t idx = eptHandle & kEptIndexMask;
  if (__builtin_expect(idx >= *eptLenPtr, 0)) {
    return nullptr;
  }
  const auto* entries = reinterpret_cast<const EptEntry*>(*eptEntriesPtr);
  const EptEntry& entry = entries[idx];
  if (__builtin_expect(entry.ptr == nullptr, 0)) {
    return nullptr;
  }
  uint32_t hgen = (eptHandle >> kEptGenShift) & kEptGenMask;
  if (__builtin_expect(hgen == 0 || ((entry.tag_flags >> 16) & kEptGenMask) != hgen, 0)) {
    return nullptr;
  }
  uint32_t kind = entry.tag_flags & 0xffu;
  if (__builtin_expect(kind == kEptKindBuffer || (allowRo && kind == kEptKindBufferRo), 1)) {
    return &entry;
  }
  return nullptr;
}

__attribute__((always_inline)) inline const EptEntry* resolveGcEptBuffer(
    const IbexJsiFastView* fv,
    uint32_t eptHandle,
    bool allowRo) noexcept {
  return resolveGcEptBufferDirect(fv->ept_entries_ptr, fv->ept_len_ptr, eptHandle, allowRo);
}

__attribute__((always_inline)) inline bool isTypedArrayAttachedFast(
    const uint8_t* base,
    const TypedArrayCell* ta) noexcept {
  uint32_t h = ta->ept_handle;
  if (__builtin_expect(h == 0 || (h & kEptArenaBit) != 0 || ta->buffer == 0, 0)) {
    return false;
  }
  const auto* ab = reinterpret_cast<const ArrayBufferCell*>(base + ta->buffer);
  if (__builtin_expect(ab->ept_handle != h, 0)) {
    return false;
  }
  uint32_t abLen = ab->header.extra;
  if (__builtin_expect((ta->header.flags() & kFlagTaAutoLen) != 0, 0)) {
    return ta->byte_offset <= abLen;
  }
  return static_cast<uint64_t>(ta->byte_offset) + static_cast<uint64_t>(ta->byte_len) <= abLen;
}

__attribute__((always_inline)) inline bool isTypedArrayDetachedDirect(
    uint8_t* const* eptEntriesPtr,
    const uint32_t* eptLenPtr,
    const uint8_t* base,
    const TypedArrayCell* ta) noexcept {
  if (__builtin_expect(
          resolveGcEptBufferDirect(eptEntriesPtr, eptLenPtr, ta->ept_handle, true) == nullptr,
          0)) {
    return true;
  }
  if (__builtin_expect(ta->buffer != 0, 1)) {
    const auto* ab = reinterpret_cast<const ArrayBufferCell*>(base + ta->buffer);
    if (__builtin_expect(ab->ept_handle != ta->ept_handle, 0)) {
      return true;
    }
    uint32_t abLen = ab->header.extra;
    if (__builtin_expect((ta->header.flags() & kFlagTaAutoLen) != 0, 0)) {
      return ta->byte_offset > abLen;
    }
    return static_cast<uint64_t>(ta->byte_offset) + static_cast<uint64_t>(ta->byte_len) > abLen;
  }
  return false;
}

__attribute__((always_inline)) inline bool isTypedArrayDetached(
    const IbexJsiFastView* fv,
    const uint8_t* base,
    const TypedArrayCell* ta) noexcept {
  return isTypedArrayDetachedDirect(fv->ept_entries_ptr, fv->ept_len_ptr, base, ta);
}

__attribute__((always_inline)) inline size_t typedArrayElemSize(uint16_t aux) noexcept {
  switch (aux) {
    case 0:
    case 1:
    case 2:
      return 1;
    case 3:
    case 4:
    case 11:
      return 2;
    case 5:
    case 6:
    case 7:
      return 4;
    case 8:
    case 9:
    case 10:
      return 8;
    default:
      return 1;
  }
}

__attribute__((always_inline)) inline const EptEntry* resolveGcEptString(
    const IbexJsiFastView* fv,
    uint32_t eptHandle) noexcept {
  if (eptHandle == 0 || (eptHandle & kEptArenaBit) != 0) {
    return nullptr;
  }
  uint32_t idx = eptHandle & kEptIndexMask;
  if (idx >= *fv->ept_len_ptr) {
    return nullptr;
  }
  const auto* entries = reinterpret_cast<const EptEntry*>(*fv->ept_entries_ptr);
  const EptEntry& entry = entries[idx];
  if (entry.ptr == nullptr) {
    return nullptr;
  }
  uint32_t hgen = (eptHandle >> kEptGenShift) & kEptGenMask;
  if (hgen == 0 || ((entry.tag_flags >> 16) & kEptGenMask) != hgen) {
    return nullptr;
  }
  if ((entry.tag_flags & 0xffu) == kEptKindString) {
    return &entry;
  }
  return nullptr;
}

__attribute__((always_inline)) inline uint32_t tryNurseryBump(
    const IbexJsiFastView* fv,
    uint32_t sizeBytes) noexcept {
  if (__builtin_expect(*fv->gc_stress_ptr, 0)) {
    return 0;
  }
  uint32_t off = *fv->nursery_ptr_ptr;
  if (__builtin_expect(off != *fv->heap_nursery_ptr_ptr, 0)) {
    return 0;
  }
  uint32_t next = off + sizeBytes;
  if (__builtin_expect(next < off || next > *fv->state_nursery_end_ptr, 0)) {
    return 0;
  }
  *fv->nursery_ptr_ptr = next;
  *fv->heap_nursery_ptr_ptr = next;
  return off;
}

__attribute__((always_inline)) inline uint32_t makeCellMeta(
    uint8_t kind,
    uint32_t flags,
    uint16_t aux) noexcept {
  return static_cast<uint32_t>(kind) | (flags & 0xff00u) |
      (static_cast<uint32_t>(aux) << 16);
}

__attribute__((always_inline)) inline bool tryPackRawToSmallValueWithBump(
    const IbexJsiFastView* fv,
    uint64_t raw,
    uint32_t& outSv) noexcept {
  if (__builtin_expect(tryPackRawToSmallValue(raw, outSv), 1)) {
    return true;
  }
  if (raw < kFirstTagBits) {
    uint32_t off = tryNurseryBump(fv, 16u);
    if (__builtin_expect(off != 0, 1)) {
      uint8_t* dst = cageBase(fv) + off;
      auto* hdr = reinterpret_cast<CellHeader*>(dst);
      hdr->meta = makeCellMeta(kKindBoxedDouble, 0, 0);
      hdr->extra = 0;
      std::memcpy(dst + 8, &raw, sizeof(raw));
      outSv = off | kStagBoxedDouble;
      return true;
    }
  }
  return false;
}

__attribute__((always_inline)) inline uint32_t readObjectSlotSv(
    const uint8_t* base,
    const ObjectCell* obj,
    uint32_t slot) noexcept {
  uint32_t icap = obj->header.aux();
  if (__builtin_expect(slot < icap, 1)) {
    return reinterpret_cast<const uint32_t*>(
        reinterpret_cast<const uint8_t*>(obj) + sizeof(ObjectCell))[slot];
  }
  uint32_t ovf = obj->overflow;
  if (__builtin_expect(ovf == 0, 0)) {
    return kSvEmpty;
  }
  const auto* sva = reinterpret_cast<const SmallValueArrayCell*>(base + ovf);
  uint32_t oidx = slot - icap;
  if (__builtin_expect(oidx >= sva->len, 0)) {
    return kSvEmpty;
  }
  return reinterpret_cast<const uint32_t*>(
      base + ovf + sizeof(SmallValueArrayCell))[oidx];
}

__attribute__((always_inline)) inline bool tryWriteObjectSlotSv(
    const IbexJsiFastView* fv,
    uint8_t* base,
    uint32_t objOff,
    uint32_t slot,
    uint32_t sv) noexcept {
  bool isPtr = (sv & kStagMask) <= kStagBoxedDouble ||
      (sv & kStagMask) == kStagCell;
  auto* obj = reinterpret_cast<ObjectCell*>(base + objOff);
  uint32_t icap = obj->header.aux();
  if (__builtin_expect(slot < icap, 1)) {
    if (isPtr && !isNurseryPtr(fv, objOff)) {
      return false;
    }
    reinterpret_cast<uint32_t*>(base + objOff + sizeof(ObjectCell))[slot] = sv;
    return true;
  }
  uint32_t ovf = obj->overflow;
  if (__builtin_expect(ovf == 0, 0)) {
    return false;
  }
  if (isPtr && !isNurseryPtr(fv, ovf)) {
    return false;
  }
  auto* sva = reinterpret_cast<SmallValueArrayCell*>(base + ovf);
  uint32_t oidx = slot - icap;
  if (__builtin_expect(oidx >= sva->len, 0)) {
    return false;
  }
  reinterpret_cast<uint32_t*>(
      base + ovf + sizeof(SmallValueArrayCell))[oidx] = sv;
  return true;
}

} // namespace facebook::ibex::fast
