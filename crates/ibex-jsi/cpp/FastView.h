#pragma once

#include "ibex_jsi.h"
#include <cmath>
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
#if defined(__ARM_NEON)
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
