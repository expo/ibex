#include "IbexRuntimeInternal.h"

namespace facebook::ibex::detail {

__attribute__((noinline)) Value IbexRuntime::getPropertySlow(
 const PropNameID& name,
 const IbexPointerValue* np,
 uint64_t objRaw) {
  if (np != nullptr && (objRaw & fast::kPtagMask) == fast::kPtagObject) {
    const uint8_t* base = cageBase_;
    const uint8_t* cellRaw = base + static_cast<uint32_t>(objRaw);
    const auto* hdr = reinterpret_cast<const fast::CellHeader*>(cellRaw);
    if (hdr->kind() == fast::kKindPromise && np->cachedAtom == fv_->then_encoded_atom) {
      const auto* pr = reinterpret_cast<const fast::PromiseCell*>(cellRaw);
      uint32_t pp = *fv_->promise_proto_ptr;
      if (pr->props == 0 && pr->proto == pp && pp != 0) {
        uint32_t curEp = *fv_->proto_epoch_ptr;
        if (__builtin_expect(cachedPromiseThenEpoch_ != curEp, 0)) {
          uint32_t ep = 0;
          uint32_t sl = UINT32_MAX;
          if (ibex_jsi_fast_promise_then_slot(rt_, &ep, &sl)) {
            cachedPromiseThenEpoch_ = ep;
            cachedPromiseThenSlot_ = sl;
          } else {
            cachedPromiseThenEpoch_ = curEp;
            cachedPromiseThenSlot_ = UINT32_MAX;
          }
        }
        if (__builtin_expect(cachedPromiseThenSlot_ != UINT32_MAX, 1)) {
          uint32_t sv = fast::readObjectSlotSv(
              base,
              reinterpret_cast<const fast::ObjectCell*>(base + pp),
              cachedPromiseThenSlot_);
          if (__builtin_expect(sv != fast::kSvEmpty, 1)) {
            return fromRawValue(fast::unpackSmallValue(base, sv));
          }
        }
      }
    }
  }
  uint64_t outRaw = fast::kEtagUndefined;
  IbexJsiError err{};
  uint32_t st = IBEX_JSI_OK;
  if (__builtin_expect(np != nullptr && np->cachedAtom != 0, 1)) {
    uint32_t icShape = 0;
    uint32_t icSlot = 0;
    st = ibex_jsi_fast_get_prop_atom_raw(
        rt_, objRaw, np->cachedAtom, &outRaw, &icShape, &icSlot, &err);
    if (__builtin_expect(st == IBEX_JSI_OK && icShape != 0, 1)) {
      auto* mutNp = const_cast<IbexPointerValue*>(np);
      mutNp->icShapeId = icShape;
      mutNp->icSlotInfo = icSlot;
      if (np->atomCacheIdx < kAtomCacheSize) {
        AtomCacheEntry& ce = atomCache_[np->atomCacheIdx];
        if (ce.encodedAtom == np->cachedAtom) {
          ce.icShapeId = icShape;
          ce.icSlotInfo = icSlot;
        }
      }
    }
  } else {
    st = ibex_jsi_fast_get_prop_val_raw(
        rt_, objRaw, readPointerRaw(name), &outRaw, &err);
  }
  throwIfError(st, err);
  return fromRawValue(outRaw);
}

Value IbexRuntime::getProperty(const Object& obj, const PropNameID& name) {
  const auto* np = pointerOf(name);
  uint64_t objRaw = readPointerRaw(obj);
  if (__builtin_expect(
          np != nullptr && (objRaw & fast::kPtagMask) == fast::kPtagObject, 1)) {
    uint32_t icShape = np->icShapeId;
    if (__builtin_expect(icShape != 0, 1)) {
      const uint8_t* base = cageBase_;
      const uint8_t* cellRaw = base + static_cast<uint32_t>(objRaw);
      const auto* hdr = reinterpret_cast<const fast::CellHeader*>(cellRaw);
      if (__builtin_expect(
              hdr->kind() == fast::kKindObject && hdr->extra == icShape, 1)) {
        uint32_t sv = fast::readObjectSlotSv(
            base,
            reinterpret_cast<const fast::ObjectCell*>(cellRaw),
            np->icSlotInfo & 0xffffu);
        if (__builtin_expect(sv == fast::kSvEmpty, 0)) {
          return Value::undefined();
        }
        return fromRawValue(fast::unpackSmallValue(base, sv));
      }
    }
  }
  return getPropertySlow(name, np, objRaw);
}

__attribute__((noinline, cold)) Value IbexRuntime::getPropertyStringSlow(
 const Object& obj,
 const IbexPointerValue* np) {
  uint64_t outRaw = fast::kEtagUndefined;
  IbexJsiError err{};
  uint32_t st = IBEX_JSI_OK;
  uint64_t nameRaw = np != nullptr ? np->rawValue : fast::kEtagUndefined;
  if (__builtin_expect((nameRaw & fast::kPtagMask) == fast::kPtagString, 1)) {
    const uint8_t* cellRaw = cageBase_ + static_cast<uint32_t>(nameRaw);
    const auto* sHdr = reinterpret_cast<const fast::CellHeader*>(cellRaw);
    uint32_t meta = sHdr->meta;
    uint32_t len = sHdr->extra;
    if (meta == (fast::kKindStringInline | fast::kFlagStrAscii) &&
        len <= kAtomCacheMaxLen) {
      uint8_t keyBuf[kAtomCacheMaxLen];
      if (len > 0) {
        std::memcpy(keyBuf, cellRaw + sizeof(fast::StringInlineCell), len);
      }
      uint8_t idx = hashAtomKey(keyBuf, len);
      AtomCacheEntry& ce = atomCache_[idx];
      uint32_t atom = 0;
      if (ce.encodedAtom != 0 && ce.len == len &&
          inlineBytesEqual32(ce.bytes, keyBuf, len)) {
        atom = ce.encodedAtom;
      } else {
        st = ibex_jsi_atom_from_utf8(rt_, keyBuf, len, &atom, &err);
        throwIfError(st, err);
        if (atom != 0) {
          fillAtomCacheEntry(ce, keyBuf, len, atom);
        }
      }
      if (atom != 0) {
        uint32_t icShape = 0;
        uint32_t icSlot = 0;
        st = ibex_jsi_fast_get_prop_atom_raw(
            rt_, readPointerRaw(obj), atom, &outRaw, &icShape, &icSlot, &err);
        throwIfError(st, err);
        if (icShape != 0 && ce.encodedAtom == atom) {
          ce.icShapeId = icShape;
          ce.icSlotInfo = icSlot;
        }
        return fromRawValue(outRaw);
      }
    }
  }
  uint64_t objRaw = readPointerRaw(obj);
  uint64_t curNameRaw = np != nullptr ? np->rawValue : fast::kEtagUndefined;
  st = (np != nullptr && np->cachedAtom != 0)
      ? ibex_jsi_fast_get_prop_atom_raw(
            rt_, objRaw, np->cachedAtom, &outRaw, nullptr, nullptr, &err)
      : ibex_jsi_fast_get_prop_val_raw(rt_, objRaw, curNameRaw, &outRaw, &err);
  throwIfError(st, err);
  return fromRawValue(outRaw);
}

Value IbexRuntime::getProperty(const Object& obj, const String& name) {
  const auto* np = pointerOf(name);
  uint64_t objRaw = readPointerRaw(obj);
  if (__builtin_expect(
          np != nullptr && (objRaw & fast::kPtagMask) == fast::kPtagObject, 1)) {
    uint64_t nameRaw = np->rawValue;
    if (__builtin_expect((nameRaw & fast::kPtagMask) == fast::kPtagString, 1)) {
      const uint8_t* base = cageBase_;
      const uint8_t* sRaw = base + static_cast<uint32_t>(nameRaw);
      const auto* sHdr = reinterpret_cast<const fast::CellHeader*>(sRaw);
      uint32_t smeta = sHdr->meta;
      uint32_t slen = sHdr->extra;
      if (__builtin_expect(
              smeta == (fast::kKindStringInline | fast::kFlagStrAscii) &&
                  slen <= kAtomCacheMaxLen,
              1)) {
        const uint8_t* bytes = sRaw + sizeof(fast::StringInlineCell);
        const AtomCacheEntry& ce = atomCache_[hashAtomKey(bytes, slen)];
        uint32_t icShape = ce.icShapeId;
        if (__builtin_expect(
                icShape != 0 && ce.len == slen &&
                    inlineBytesEqual32(ce.bytes, bytes, slen),
                1)) {
          const uint8_t* cellRaw = base + static_cast<uint32_t>(objRaw);
          const auto* hdr = reinterpret_cast<const fast::CellHeader*>(cellRaw);
          if (__builtin_expect(
                  hdr->kind() == fast::kKindObject && hdr->extra == icShape, 1)) {
            uint32_t sv = fast::readObjectSlotSv(
                base,
                reinterpret_cast<const fast::ObjectCell*>(cellRaw),
                ce.icSlotInfo & 0xffffu);
            if (__builtin_expect(sv == fast::kSvEmpty, 0)) {
              return Value::undefined();
            }
            return fromRawValue(fast::unpackSmallValue(base, sv));
          }
        }
      }
    }
  }
  return getPropertyStringSlow(obj, np);
}

Value IbexRuntime::getProperty(const Object& obj, const Value& name) {
  uint64_t outRaw = fast::kEtagUndefined;
  IbexJsiError err{};
  uint32_t st = ibex_jsi_fast_get_prop_val_raw(
      rt_, readPointerRaw(obj), valueToRaw(name), &outRaw, &err);
  throwIfError(st, err);
  return fromRawValue(outRaw);
}

__attribute__((noinline)) bool IbexRuntime::hasPropertySlow(
    const Object& obj,
    const PropNameID& name,
    const IbexPointerValue* np,
    uint64_t objRaw) {
  bool has = false;
  IbexJsiError err{};
  if (__builtin_expect(np != nullptr && np->cachedAtom != 0, 1)) {
    uint32_t icShape = 0;
    uint32_t icSlot = 0;
    uint32_t missShape = 0;
    uint32_t missEpoch = 0;
    uint32_t st = ibex_jsi_fast_has_prop_atom_raw(
        rt_, objRaw, np->cachedAtom, &has, &icShape, &icSlot, &missShape, &missEpoch, &err);
    throwIfError(st, err);
    auto* mutNp = const_cast<IbexPointerValue*>(np);
    if (icShape != 0) {
      mutNp->icShapeId = icShape;
      mutNp->icSlotInfo = icSlot;
      if (np->atomCacheIdx < kAtomCacheSize) {
        AtomCacheEntry& ce = atomCache_[np->atomCacheIdx];
        if (ce.encodedAtom == np->cachedAtom) {
          ce.icShapeId = icShape;
          ce.icSlotInfo = icSlot;
        }
      }
    } else if (missShape != 0) {
      mutNp->icMissShapeId = missShape;
      mutNp->icMissEpoch = missEpoch;
      if (np->atomCacheIdx < kAtomCacheSize) {
        AtomCacheEntry& ce = atomCache_[np->atomCacheIdx];
        if (ce.encodedAtom == np->cachedAtom) {
          ce.icMissShapeId = missShape;
          ce.icMissEpoch = missEpoch;
        }
      }
    }
    return has;
  }
  uint32_t st = ibex_jsi_object_has_prop(rt_, handleOf(obj), handleOf(name), &has, &err);
  throwIfError(st, err);
  return has;
}

bool IbexRuntime::hasProperty(const Object& obj, const PropNameID& name) {
  const auto* np = pointerOf(name);
  uint64_t objRaw = readPointerRaw(obj);
  if (__builtin_expect(
          np != nullptr && (objRaw & fast::kPtagMask) == fast::kPtagObject, 1)) {
    const uint8_t* base = cageBase_;
    const uint8_t* cellRaw = base + static_cast<uint32_t>(objRaw);
    const auto* hdr = reinterpret_cast<const fast::CellHeader*>(cellRaw);
    if (__builtin_expect(hdr->kind() == fast::kKindObject, 1)) {
      uint32_t shape = hdr->extra;
      if (__builtin_expect(np->icShapeId != 0 && shape == np->icShapeId, 1)) {
        uint32_t sv = fast::readObjectSlotSv(
            base,
            reinterpret_cast<const fast::ObjectCell*>(cellRaw),
            np->icSlotInfo & 0xffffu);
        if (__builtin_expect(sv != fast::kSvEmpty, 1)) {
          return true;
        }
      }
      if (__builtin_expect(
              np->icMissShapeId != 0 && shape == np->icMissShapeId &&
                  *fv_->proto_epoch_ptr == np->icMissEpoch,
              1)) {
        return false;
      }
    }
  }
  return hasPropertySlow(obj, name, np, objRaw);
}

__attribute__((noinline, cold)) bool IbexRuntime::hasPropertyStringSlow(
    const Object& obj,
    const IbexPointerValue* np) {
  bool has = false;
  IbexJsiError err{};
  uint64_t nameRaw = np != nullptr ? np->rawValue : fast::kEtagUndefined;
  if (__builtin_expect((nameRaw & fast::kPtagMask) == fast::kPtagString, 1)) {
    const uint8_t* cellRaw = cageBase_ + static_cast<uint32_t>(nameRaw);
    const auto* sHdr = reinterpret_cast<const fast::CellHeader*>(cellRaw);
    uint32_t meta = sHdr->meta;
    uint32_t len = sHdr->extra;
    if (meta == (fast::kKindStringInline | fast::kFlagStrAscii) &&
        len <= kAtomCacheMaxLen) {
      uint8_t keyBuf[kAtomCacheMaxLen];
      if (len > 0) {
        std::memcpy(keyBuf, cellRaw + sizeof(fast::StringInlineCell), len);
      }
      uint8_t idx = hashAtomKey(keyBuf, len);
      AtomCacheEntry& ce = atomCache_[idx];
      uint32_t atom = 0;
      if (ce.encodedAtom != 0 && ce.len == len &&
          inlineBytesEqual32(ce.bytes, keyBuf, len)) {
        atom = ce.encodedAtom;
      } else {
        uint32_t st = ibex_jsi_atom_from_utf8(rt_, keyBuf, len, &atom, &err);
        throwIfError(st, err);
        if (atom != 0) {
          fillAtomCacheEntry(ce, keyBuf, len, atom);
        }
      }
      if (atom != 0) {
        uint32_t icShape = 0;
        uint32_t icSlot = 0;
        uint32_t missShape = 0;
        uint32_t missEpoch = 0;
        uint32_t st = ibex_jsi_fast_has_prop_atom_raw(
            rt_, readPointerRaw(obj), atom, &has, &icShape, &icSlot, &missShape, &missEpoch, &err);
        throwIfError(st, err);
        if (ce.encodedAtom == atom) {
          if (icShape != 0) {
            ce.icShapeId = icShape;
            ce.icSlotInfo = icSlot;
          } else if (missShape != 0) {
            ce.icMissShapeId = missShape;
            ce.icMissEpoch = missEpoch;
          }
        }
        return has;
      }
    }
  }
  uint32_t st = (np != nullptr && np->cachedAtom != 0)
      ? ibex_jsi_fast_has_prop_atom_raw(
            rt_, readPointerRaw(obj), np->cachedAtom, &has, nullptr, nullptr, nullptr, nullptr, &err)
      : ibex_jsi_object_has_prop(rt_, handleOf(obj), np != nullptr ? np->handle : 0, &has, &err);
  throwIfError(st, err);
  return has;
}

bool IbexRuntime::hasProperty(const Object& obj, const String& name) {
  const auto* np = pointerOf(name);
  uint64_t objRaw = readPointerRaw(obj);
  if (__builtin_expect(
          np != nullptr && (objRaw & fast::kPtagMask) == fast::kPtagObject, 1)) {
    uint64_t nameRaw = np->rawValue;
    if (__builtin_expect((nameRaw & fast::kPtagMask) == fast::kPtagString, 1)) {
      const uint8_t* base = cageBase_;
      const uint8_t* sRaw = base + static_cast<uint32_t>(nameRaw);
      const auto* sHdr = reinterpret_cast<const fast::CellHeader*>(sRaw);
      uint32_t smeta = sHdr->meta;
      uint32_t slen = sHdr->extra;
      if (__builtin_expect(
              smeta == (fast::kKindStringInline | fast::kFlagStrAscii) &&
                  slen <= kAtomCacheMaxLen,
              1)) {
        const uint8_t* bytes = sRaw + sizeof(fast::StringInlineCell);
        const AtomCacheEntry& ce = atomCache_[hashAtomKey(bytes, slen)];
        if (__builtin_expect(
                ce.encodedAtom != 0 && ce.len == slen &&
                    inlineBytesEqual32(ce.bytes, bytes, slen),
                1)) {
          const uint8_t* cellRaw = base + static_cast<uint32_t>(objRaw);
          const auto* hdr = reinterpret_cast<const fast::CellHeader*>(cellRaw);
          if (__builtin_expect(hdr->kind() == fast::kKindObject, 1)) {
            uint32_t shape = hdr->extra;
            if (__builtin_expect(ce.icShapeId != 0 && shape == ce.icShapeId, 1)) {
              uint32_t sv = fast::readObjectSlotSv(
                  base,
                  reinterpret_cast<const fast::ObjectCell*>(cellRaw),
                  ce.icSlotInfo & 0xffffu);
              if (__builtin_expect(sv != fast::kSvEmpty, 1)) {
                return true;
              }
            }
            if (__builtin_expect(
                    ce.icMissShapeId != 0 && shape == ce.icMissShapeId &&
                        *fv_->proto_epoch_ptr == ce.icMissEpoch,
                    1)) {
              return false;
            }
          }
        }
      }
    }
  }
  return hasPropertyStringSlow(obj, np);
}

bool IbexRuntime::hasProperty(const Object& obj, const Value& name) {
  bool has = false;
  IbexJsiError err{};
  uint32_t st = ibex_jsi_object_has_prop_val(
      rt_, handleOf(obj), toBorrowedCValue(name), &has, &err);
  throwIfError(st, err);
  return has;
}

void IbexRuntime::setPropertyValue(
 const Object& obj,
 const PropNameID& name,
 const Value& value) {
  const auto* np = pointerOf(name);
  uint64_t objRaw = readPointerRaw(obj);
  uint64_t valRaw = valueToRaw(value);
  AtomCacheEntry* cacheEntry = nullptr;
  if (__builtin_expect(
          np != nullptr && (objRaw & fast::kPtagMask) == fast::kPtagObject, 1)) {
    uint32_t icShape = np->icShapeId;
    uint32_t icSlot = np->icSlotInfo;
    uint32_t addFrom = np->icAddFromShape;
    uint32_t addTo = np->icAddToShape;
    uint32_t addSlot = np->icAddSlot;
    uint32_t addEpoch = np->icAddEpoch;
    if (np->atomCacheIdx < kAtomCacheSize) {
      AtomCacheEntry& ce = atomCache_[np->atomCacheIdx];
      if (ce.encodedAtom == np->cachedAtom) {
        cacheEntry = &ce;
        if (icShape == 0) {
          icShape = ce.icShapeId;
          icSlot = ce.icSlotInfo;
        }
        if (addFrom == 0) {
          addFrom = ce.icAddFromShape;
          addTo = ce.icAddToShape;
          addSlot = ce.icAddSlot;
          addEpoch = ce.icAddEpoch;
        }
      }
    }
    uint8_t* base = cageBase_;
    uint32_t objOff = static_cast<uint32_t>(objRaw);
    const auto* hdr = reinterpret_cast<const fast::CellHeader*>(base + objOff);
    if (__builtin_expect(hdr->kind() == fast::kKindObject, 1)) {
      // Fast path 1: overwrite existing writable own data property.
      if (icShape != 0 && (icSlot & (1u << 16)) != 0 && hdr->extra == icShape) {
        uint32_t sv = 0;
        if (fast::tryPackRawToSmallValueWithBump(fv_, valRaw, sv) &&
            fast::tryWriteObjectSlotSv(fv_, base, objOff, icSlot & 0xffffu, sv)) {
          return;
        }
      }
      // Fast path 2: add new own data property via cached shape transition (inline + nursery overflow).
      if (addFrom != 0 && hdr->extra == addFrom && hdr->flags() == 0 &&
          hdr->aux() == 4u && *fv_->proto_epoch_ptr == addEpoch) {
        uint32_t sv = 0;
        if (fast::tryPackRawToSmallValueWithBump(fv_, valRaw, sv)) {
          bool isPtr = (sv & fast::kStagMask) <= fast::kStagBoxedDouble ||
              (sv & fast::kStagMask) == fast::kStagCell;
          auto* objCell = reinterpret_cast<fast::ObjectCell*>(base + objOff);
          if (addSlot < 4u) {
            if (!isPtr || fast::isNurseryPtr(fv_, objOff)) {
              reinterpret_cast<uint32_t*>(
                  base + objOff + sizeof(fast::ObjectCell))[addSlot] = sv;
              objCell->header.extra = addTo;
              return;
            }
          } else {
            uint32_t ovIdx = addSlot - 4u;
            uint32_t ovf = objCell->overflow;
            if (ovf == 0) {
              if (ovIdx == 0 && fast::isNurseryPtr(fv_, objOff)) {
                constexpr uint32_t kInitOvCap = 8u;
                constexpr uint32_t kOvSz =
                    (sizeof(fast::SmallValueArrayCell) + kInitOvCap * 4u + 7u) & ~7u;
                if (uint32_t ovOff = fast::tryNurseryBump(fv_, kOvSz)) {
                  auto* sva =
                      reinterpret_cast<fast::SmallValueArrayCell*>(base + ovOff);
                  sva->header.meta =
                      fast::makeCellMeta(fast::kKindSmallValArray, 0, 0);
                  sva->header.extra = kInitOvCap;
                  sva->len = 1u;
                  sva->pad = 0;
                  auto* ovSlots = reinterpret_cast<uint32_t*>(
                      base + ovOff + sizeof(fast::SmallValueArrayCell));
                  ovSlots[0] = sv;
                  for (uint32_t k = 1u; k < kInitOvCap; ++k) {
                    ovSlots[k] = fast::kSvEmpty;
                  }
                  objCell->overflow = ovOff;
                  objCell->header.extra = addTo;
                  return;
                }
              }
            } else {
              auto* sva =
                  reinterpret_cast<fast::SmallValueArrayCell*>(base + ovf);
              if (ovIdx < sva->header.extra && ovIdx <= sva->len &&
                  (!isPtr || fast::isNurseryPtr(fv_, ovf))) {
                auto* ovSlots = reinterpret_cast<uint32_t*>(
                    base + ovf + sizeof(fast::SmallValueArrayCell));
                ovSlots[ovIdx] = sv;
                if (ovIdx == sva->len) {
                  sva->len = ovIdx + 1u;
                }
                objCell->header.extra = addTo;
                return;
              }
            }
          }
        }
      }
    }
  }
  IbexJsiError err{};
  uint32_t st = IBEX_JSI_OK;
  if (__builtin_expect(np != nullptr && np->cachedAtom != 0, 1)) {
    uint32_t icShape = 0;
    uint32_t icSlot = 0;
    uint32_t addFrom = 0;
    uint32_t addTo = 0;
    uint32_t addSlot = 0;
    uint32_t addEpoch = 0;
    st = ibex_jsi_fast_set_prop_atom_raw(
        rt_,
        objRaw,
        np->cachedAtom,
        valRaw,
        &icShape,
        &icSlot,
        &addFrom,
        &addTo,
        &addSlot,
        &addEpoch,
        &err);
    if (__builtin_expect(st == IBEX_JSI_OK, 1)) {
      auto* mutNp = const_cast<IbexPointerValue*>(np);
      if (icShape != 0) {
        mutNp->icShapeId = icShape;
        mutNp->icSlotInfo = icSlot;
        if (cacheEntry != nullptr) {
          cacheEntry->icShapeId = icShape;
          cacheEntry->icSlotInfo = icSlot;
        }
      }
      if (addFrom != 0) {
        mutNp->icAddFromShape = addFrom;
        mutNp->icAddToShape = addTo;
        mutNp->icAddSlot = addSlot;
        mutNp->icAddEpoch = addEpoch;
        if (cacheEntry != nullptr) {
          cacheEntry->icAddFromShape = addFrom;
          cacheEntry->icAddToShape = addTo;
          cacheEntry->icAddSlot = addSlot;
          cacheEntry->icAddEpoch = addEpoch;
        }
      }
    }
  } else {
    st = ibex_jsi_fast_set_prop_val_raw(
        rt_, objRaw, readPointerRaw(name), valRaw, &err);
  }
  throwIfError(st, err);
}

void IbexRuntime::setPropertyValue(
 const Object& obj,
 const String& name,
 const Value& value) {
  IbexJsiError err{};
  const auto* np = pointerOf(name);
  uint64_t objRaw = readPointerRaw(obj);
  uint64_t valRaw = valueToRaw(value);
  uint32_t st = (np != nullptr && np->cachedAtom != 0)
      ? ibex_jsi_fast_set_prop_atom_raw(
            rt_,
            objRaw,
            np->cachedAtom,
            valRaw,
            nullptr,
            nullptr,
            nullptr,
            nullptr,
            nullptr,
            nullptr,
            &err)
      : ibex_jsi_fast_set_prop_val_raw(rt_, objRaw, readPointerRaw(name), valRaw, &err);
  throwIfError(st, err);
}

void IbexRuntime::setPropertyValue(
 const Object& obj,
 const Value& name,
 const Value& value) {
  IbexJsiError err{};
  uint32_t st = ibex_jsi_fast_set_prop_val_raw(
      rt_, readPointerRaw(obj), valueToRaw(name), valueToRaw(value), &err);
  throwIfError(st, err);
}

void IbexRuntime::deleteProperty(const Object& obj, const PropNameID& name) {
  IbexJsiError err{};
  const auto* np = pointerOf(name);
  uint32_t st = (np != nullptr && np->cachedAtom != 0 && np->rawValue == fast::kEtagUndefined)
      ? ibex_jsi_object_delete_prop_atom(rt_, handleOf(obj), np->cachedAtom, &err)
      : ibex_jsi_object_delete_prop(rt_, handleOf(obj), handleOf(name), &err);
  throwIfError(st, err);
}

void IbexRuntime::deleteProperty(const Object& obj, const String& name) {
  IbexJsiError err{};
  uint32_t st =
      ibex_jsi_object_delete_prop(rt_, handleOf(obj), handleOf(name), &err);
  throwIfError(st, err);
}

void IbexRuntime::deleteProperty(const Object& obj, const Value& name) {
  IbexJsiError err{};
  uint32_t st = ibex_jsi_object_delete_prop_val(
      rt_, handleOf(obj), toBorrowedCValue(name), &err);
  throwIfError(st, err);
}

bool IbexRuntime::isArray(const Object& obj) const {
  const fast::CellHeader* hdr = objectCellHeader(obj);
  if (__builtin_expect(hdr != nullptr, 1)) {
    uint8_t k = hdr->kind();
    if (k == fast::kKindArray) {
      return true;
    }
    if (__builtin_expect(k != fast::kKindProxy, 1)) {
      return false;
    }
  }
  return ibex_jsi_object_is_array(rt_, handleOf(obj));
}

bool IbexRuntime::isArrayBuffer(const Object& obj) const {
  const fast::CellHeader* hdr = objectCellHeader(obj);
  if (__builtin_expect(hdr != nullptr, 1)) {
    return hdr->kind() == fast::kKindArrayBuffer &&
        (hdr->flags() & fast::kFlagAbShared) == 0;
  }
  return false;
}

bool IbexRuntime::isTypedArray(const Object& obj) const {
  const fast::CellHeader* hdr = objectCellHeader(obj);
  if (__builtin_expect(hdr != nullptr, 1)) {
    return hdr->kind() == fast::kKindTypedArray;
  }
  return false;
}

bool IbexRuntime::isUint8Array(const Object& obj) const {
  const fast::CellHeader* hdr = objectCellHeader(obj);
  if (__builtin_expect(hdr != nullptr, 1)) {
    return hdr->kind() == fast::kKindTypedArray && hdr->aux() == 0;
  }
  return false;
}

bool IbexRuntime::isFunction(const Object& obj) const {
  const fast::CellHeader* hdr = objectCellHeader(obj);
  if (__builtin_expect(hdr != nullptr, 1)) {
    uint8_t k = hdr->kind();
    if (k == fast::kKindClosure || k == fast::kKindNativeFn) {
      return true;
    }
    if (__builtin_expect(k != fast::kKindProxy, 1)) {
      return false;
    }
  }
  return ibex_jsi_object_is_function(rt_, handleOf(obj));
}

Array IbexRuntime::getPropertyNames(const Object& obj) {
  const fast::CellHeader* hdr = objectCellHeader(obj);
  if (__builtin_expect(hdr != nullptr, 1)) {
    uint8_t k = hdr->kind();
    if (k == fast::kKindMap || k == fast::kKindSet ||
        (k == fast::kKindObject && hdr->extra == fv_->default_obj_shape)) {
      uint32_t curEp = *fv_->proto_epoch_ptr;
      uint64_t curGc = *fv_->minor_gcs_ptr + *fv_->major_gcs_ptr;
      if (__builtin_expect(
              cachedEmptyForInEpoch_ != curEp || cachedEmptyForInGc_ != curGc, 0)) {
        uint32_t ep = 0;
        uint32_t mp = 0;
        uint32_t sp = 0;
        if (ibex_jsi_fast_empty_for_in_info(rt_, &ep, &mp, &sp)) {
          cachedEmptyForInEpoch_ = ep;
          cachedEmptyForInGc_ = curGc;
          cachedMapProtoOff_ = mp;
          cachedSetProtoOff_ = sp;
        } else {
          cachedEmptyForInEpoch_ = 0;
          cachedEmptyForInGc_ = curGc;
          cachedMapProtoOff_ = 0;
          cachedSetProtoOff_ = 0;
        }
      }
      if (__builtin_expect(cachedEmptyForInEpoch_ == curEp && curEp != 0, 1)) {
        if (k == fast::kKindObject) {
          const auto* o = reinterpret_cast<const fast::ObjectCell*>(hdr);
          if (o->proto == *fv_->object_proto_ptr) {
            return createArray(0);
          }
        } else {
          const auto* c = reinterpret_cast<const fast::CollectionCell*>(hdr);
          uint32_t expectedProto =
              (k == fast::kKindMap) ? cachedMapProtoOff_ : cachedSetProtoOff_;
          if (c->props == 0 && expectedProto != 0 && c->proto == expectedProto) {
            return createArray(0);
          }
        }
      }
    }
  }
  IbexJsiHandle h = 0;
  IbexJsiError err{};
  uint32_t st =
      ibex_jsi_object_get_property_names(rt_, handleOf(obj), &h, &err);
  throwIfError(st, err);
  return makeExistingHandle<Array>(h);
}

WeakObject IbexRuntime::createWeakObject(const Object& obj) {
  IbexJsiHandle h = 0;
  IbexJsiError err{};
  uint32_t st = ibex_jsi_weak_create(rt_, handleOf(obj), &h, &err);
  throwIfError(st, err);
  return makeExistingHandle<WeakObject>(h);
}

Value IbexRuntime::lockWeakObject(const WeakObject& weak) {
  const auto* pv = pointerOf(weak);
  if (__builtin_expect(pv != nullptr, 1)) {
    uint64_t raw = pv->rawValue;
    if (__builtin_expect((raw & fast::kPtagMask) == fast::kPtagObject, 1)) {
      const uint8_t* base = cageBase_;
      const auto* wr =
          reinterpret_cast<const fast::WeakRefCell*>(base + static_cast<uint32_t>(raw));
      if (__builtin_expect(wr->header.kind() == fast::kKindWeakRef, 1)) {
        uint64_t targetRaw = fast::unpackSmallValue(base, wr->target);
        return targetRaw == fast::kEtagUndefined ? Value::undefined() : fromRawValue(targetRaw);
      }
      return Value::undefined();
    }
  }
  return fromOwnedCValue(ibex_jsi_weak_lock(rt_, handleOf(weak)));
}

Array IbexRuntime::createArray(size_t length) {
  if (length == 0) {
    constexpr uint32_t kCap = 4u;
    constexpr uint32_t kDaSz =
        (sizeof(fast::DoubleArrayCell) + kCap * sizeof(double) + 7u) & ~7u;
    constexpr uint32_t kArrSz = (sizeof(fast::ArrayCell) + 7u) & ~7u;
    if (uint32_t daOff = fast::tryNurseryBump(fv_, kDaSz + kArrSz)) {
      uint8_t* base = cageBase_;
      auto* da = reinterpret_cast<fast::DoubleArrayCell*>(base + daOff);
      da->header.meta = fast::makeCellMeta(fast::kKindDoubleArray, 0, 0);
      da->header.extra = kCap;
      da->len = 0;
      da->pad = 0;
      uint32_t arrOff = daOff + kDaSz;
      auto* ac = reinterpret_cast<fast::ArrayCell*>(base + arrOff);
      ac->header.meta = fast::makeCellMeta(fast::kKindArray, 0, fast::kElemPackedDouble);
      ac->header.extra = 0;
      ac->proto = *fv_->array_proto_ptr;
      ac->storage = daOff;
      ac->props = 0;
      ac->shape_id = 0;
      return makeRaw<Array>(fast::kPtagObject | static_cast<uint64_t>(arrOff));
    }
  } else if (__builtin_expect(length <= 16, 1)) {
    uint32_t cap = length < 4 ? 4u : static_cast<uint32_t>(length);
    uint32_t svSz = static_cast<uint32_t>((sizeof(fast::SmallValueArrayCell) + cap * 4u + 7u) & ~7u);
    uint32_t arrSz = static_cast<uint32_t>((sizeof(fast::ArrayCell) + 7u) & ~7u);
    if (uint32_t svOff = fast::tryNurseryBump(fv_, svSz + arrSz)) {
      uint8_t* base = cageBase_;
      auto* sv = reinterpret_cast<fast::SmallValueArrayCell*>(base + svOff);
      sv->header.meta = fast::makeCellMeta(fast::kKindSmallValArray, 0, 0);
      sv->header.extra = cap;
      sv->len = static_cast<uint32_t>(length);
      sv->pad = 0;
      auto* slots = reinterpret_cast<uint32_t*>(base + svOff + sizeof(fast::SmallValueArrayCell));
      for (uint32_t i = 0; i < static_cast<uint32_t>(length); ++i) {
        slots[i] = fast::kSvUndefined;
      }
      for (uint32_t i = static_cast<uint32_t>(length); i < cap; ++i) {
        slots[i] = fast::kSvEmpty;
      }
      uint32_t arrOff = svOff + svSz;
      auto* ac = reinterpret_cast<fast::ArrayCell*>(base + arrOff);
      ac->header.meta = fast::makeCellMeta(fast::kKindArray, 0, fast::kElemPackedValues);
      ac->header.extra = static_cast<uint32_t>(length);
      ac->proto = *fv_->array_proto_ptr;
      ac->storage = svOff;
      ac->props = 0;
      ac->shape_id = 0;
      return makeRaw<Array>(fast::kPtagObject | static_cast<uint64_t>(arrOff));
    }
  }
  uint64_t raw = 0;
  IbexJsiError err{};
  uint32_t st = ibex_jsi_fast_array_create(rt_, length, &raw, &err);
  throwIfError(st, err);
  return makeRaw<Array>(raw);
}

ArrayBuffer IbexRuntime::createArrayBuffer(std::shared_ptr<MutableBuffer> buffer) {
  if (!buffer) {
    throw JSINativeException("MutableBuffer cannot be null");
  }
  auto* owner = new std::shared_ptr<MutableBuffer>(std::move(buffer));
  uint64_t raw = 0;
  IbexJsiError err{};
  uint32_t st = ibex_jsi_fast_array_buffer_create_mutable_raw(
      rt_,
      (*owner)->data(),
      (*owner)->size(),
      owner,
      &destroyMutableBufferPtr,
      &raw,
      &err);
  if (st != IBEX_JSI_OK) {
    delete owner;
    throwIfError(st, err);
  }
  return makeRaw<ArrayBuffer>(raw);
}

std::shared_ptr<MutableBuffer> IbexRuntime::tryGetMutableBuffer(
 const ArrayBuffer& arrayBuffer) {
  void* raw =
      ibex_jsi_array_buffer_get_mutable_owner(rt_, handleOf(arrayBuffer));
  if (raw == nullptr) {
    return nullptr;
  }
  return *static_cast<std::shared_ptr<MutableBuffer>*>(raw);
}

size_t IbexRuntime::size(const Array& arr) {
  const fast::CellHeader* hdr = objectCellHeader(arr);
  if (__builtin_expect(hdr != nullptr && hdr->kind() == fast::kKindArray, 1)) {
    return hdr->extra;
  }
  size_t len = 0;
  IbexJsiError err{};
  uint32_t st = ibex_jsi_array_size(rt_, handleOf(arr), &len, &err);
  throwIfError(st, err);
  return len;
}

size_t IbexRuntime::size(const ArrayBuffer& ab) {
  const fast::CellHeader* hdr = objectCellHeader(ab);
  if (__builtin_expect(hdr != nullptr && hdr->kind() == fast::kKindArrayBuffer, 1)) {
    const auto* cell = reinterpret_cast<const fast::ArrayBufferCell*>(hdr);
    if (cell->ept_handle == 0) {
      return cell->header.extra;
    }
    if (fast::resolveGcEptBufferDirect(eptEntriesPtr_, eptLenPtr_, cell->ept_handle, true) !=
        nullptr) {
      return cell->header.extra;
    }
  }
  return ibex_jsi_array_buffer_size(rt_, handleOf(ab));
}

uint8_t* IbexRuntime::data(const ArrayBuffer& ab) {
  const fast::CellHeader* hdr = objectCellHeader(ab);
  if (__builtin_expect(hdr != nullptr && hdr->kind() == fast::kKindArrayBuffer, 1)) {
    const auto* cell = reinterpret_cast<const fast::ArrayBufferCell*>(hdr);
    if ((cell->header.flags() &
         (fast::kFlagAbResizable | fast::kFlagAbShared | fast::kFlagHostArena)) != 0) {
      return nullptr;
    }
    if (cell->ept_handle == 0) {
      return nullptr;
    }
    if (const fast::EptEntry* entry = fast::resolveGcEptBufferDirect(
            eptEntriesPtr_, eptLenPtr_, cell->ept_handle, false)) {
      return entry->ptr;
    }
  }
  return ibex_jsi_array_buffer_data(rt_, handleOf(ab));
}

bool IbexRuntime::detached(const ArrayBuffer& ab) {
  const fast::CellHeader* hdr = objectCellHeader(ab);
  if (__builtin_expect(hdr != nullptr && hdr->kind() == fast::kKindArrayBuffer, 1)) {
    const auto* cell = reinterpret_cast<const fast::ArrayBufferCell*>(hdr);
    if (cell->ept_handle == 0 && cell->header.extra == 0) {
      return false;
    }
    if (fast::resolveGcEptBuffer(fv_, cell->ept_handle, true) != nullptr) {
      return false;
    }
  }
  return ibex_jsi_array_buffer_detached(rt_, handleOf(ab));
}

Value IbexRuntime::getValueAtIndex(const Array& arr, size_t i) {
  const fast::CellHeader* hdr = objectCellHeader(arr);
  if (__builtin_expect(hdr != nullptr && hdr->kind() == fast::kKindArray, 1)) {
    const auto* cell = reinterpret_cast<const fast::ArrayCell*>(hdr);
    if (__builtin_expect(
            cell->props == 0 && i < cell->header.extra && cell->storage != 0, 1)) {
      const uint8_t* base = cageBase_;
      uint16_t ek = cell->header.aux();
      if (ek == fast::kElemPackedDouble) {
        const auto* da =
            reinterpret_cast<const fast::DoubleArrayCell*>(base + cell->storage);
        if (__builtin_expect(i < da->len, 1)) {
          double d;
          std::memcpy(
              &d,
              base + cell->storage + sizeof(fast::DoubleArrayCell) + i * sizeof(double),
              sizeof(d));
          return Value(d);
        }
      } else if (ek == fast::kElemPackedValues || ek == fast::kElemHoleyValues) {
        const auto* sva =
            reinterpret_cast<const fast::SmallValueArrayCell*>(base + cell->storage);
        if (__builtin_expect(i < sva->len, 1)) {
          uint32_t sv = reinterpret_cast<const uint32_t*>(
              base + cell->storage + sizeof(fast::SmallValueArrayCell))[i];
          if (__builtin_expect(sv != fast::kSvEmpty, 1)) {
            return fromRawValue(fast::unpackSmallValue(base, sv));
          }
        }
      }
    }
  }
  uint64_t outRaw = fast::kEtagUndefined;
  IbexJsiError err{};
  uint32_t st =
      ibex_jsi_fast_array_get_raw(rt_, readPointerRaw(arr), i, &outRaw, &err);
  throwIfError(st, err);
  return fromRawValue(outRaw);
}

void IbexRuntime::setValueAtIndexImpl(const Array& arr, size_t i, const Value& value)
 {
  const fast::CellHeader* hdr = objectCellHeader(arr);
  if (__builtin_expect(
          hdr != nullptr && hdr->kind() == fast::kKindArray &&
              (hdr->flags() & fast::kFlagFrozen) == 0,
          1)) {
    const auto* cell = reinterpret_cast<const fast::ArrayCell*>(hdr);
    if (__builtin_expect(
            cell->props == 0 && i < cell->header.extra && cell->storage != 0, 1)) {
      uint8_t* base = cageBase_;
      uint16_t ek = cell->header.aux();
      if (ek == fast::kElemPackedDouble && value.isNumber()) {
        auto* da = reinterpret_cast<fast::DoubleArrayCell*>(base + cell->storage);
        if (__builtin_expect(i < da->len, 1)) {
          uint64_t d = fast::packDoubleRaw(value.getNumber());
          std::memcpy(
              base + cell->storage + sizeof(fast::DoubleArrayCell) + i * sizeof(double),
              &d,
              sizeof(d));
          return;
        }
      } else if (ek == fast::kElemPackedValues || ek == fast::kElemHoleyValues) {
        auto* sva = reinterpret_cast<fast::SmallValueArrayCell*>(base + cell->storage);
        if (__builtin_expect(i < sva->len, 1)) {
          auto* elems = reinterpret_cast<uint32_t*>(
              base + cell->storage + sizeof(fast::SmallValueArrayCell));
          if (__builtin_expect(elems[i] != fast::kSvEmpty, 1)) {
            if (value.isBool()) {
              elems[i] = value.getBool() ? fast::kSvTrue : fast::kSvFalse;
              return;
            }
            if (value.isUndefined()) {
              elems[i] = fast::kSvUndefined;
              return;
            }
            if (value.isNull()) {
              elems[i] = fast::kSvNull;
              return;
            }
            uint64_t raw = valueToRaw(value);
            uint32_t sv = 0;
            if (fast::tryPackRawToSmallValue(raw, sv)) {
              bool isPtr = (sv & fast::kStagMask) <= fast::kStagBoxedDouble ||
                  (sv & fast::kStagMask) == fast::kStagCell;
              if (!isPtr || fast::isNurseryPtr(fv_, cell->storage)) {
                elems[i] = sv;
                return;
              }
            }
          }
        }
      }
    }
  }
  IbexJsiError err{};
  uint32_t st = ibex_jsi_fast_array_set_raw(
      rt_, readPointerRaw(arr), i, valueToRaw(value), &err);
  throwIfError(st, err);
}

size_t IbexRuntime::push(const Array& arr, const Value* elements, size_t count) {
  if (count == 0) {
    return size(arr);
  }
  // Zero-FFI fast path for dense mutable arrays with clean Array.prototype/Object.prototype.
  uint64_t arrRaw = readPointerRaw(arr);
  if (__builtin_expect((arrRaw & fast::kPtagMask) == fast::kPtagObject, 1)) {
    uint32_t arrOff = static_cast<uint32_t>(arrRaw);
    uint8_t* base = cageBase_;
    auto* cell = reinterpret_cast<fast::ArrayCell*>(base + arrOff);
    uint32_t curEp = *fv_->proto_epoch_ptr;
    if (__builtin_expect(cachedArrayProtoEpoch_ != curEp, 0)) {
      cachedArrayProtoEpoch_ = ibex_jsi_fast_array_proto_clean_epoch(rt_);
    }
    if (__builtin_expect(
            cell->header.kind() == fast::kKindArray &&
                (cell->header.flags() & fast::kFlagFrozen) == 0 &&
                cell->props == 0 && cell->storage != 0 &&
                cell->proto == *fv_->array_proto_ptr &&
                cachedArrayProtoEpoch_ == curEp && curEp != 0,
            1)) {
      uint32_t curLen = cell->header.extra;
      uint64_t newLen64 = static_cast<uint64_t>(curLen) + static_cast<uint64_t>(count);
      if (newLen64 <= 0x0fffffffULL) {
        uint32_t newLen = static_cast<uint32_t>(newLen64);
        uint16_t ek = cell->header.aux();
        bool arrInNursery = fast::isNurseryPtr(fv_, arrOff);
        if (ek == fast::kElemPackedDouble) {
          auto* da = reinterpret_cast<fast::DoubleArrayCell*>(base + cell->storage);
          if (da->len == curLen) {
            bool allNum = true;
            for (size_t i = 0; i < count; ++i) {
              if (!elements[i].isNumber()) {
                allNum = false;
                break;
              }
            }
            if (allNum) {
              if (newLen <= da->header.extra) {
                auto* dst = reinterpret_cast<double*>(
                    base + cell->storage + sizeof(fast::DoubleArrayCell)) + curLen;
                for (size_t i = 0; i < count; ++i) {
                  const uint64_t bits = fast::packDoubleRaw(elements[i].getNumber());
                  std::memcpy(&dst[i], &bits, sizeof(bits));
                }
                da->len = newLen;
                cell->header.extra = newLen;
                return newLen;
              }
              if (arrInNursery && newLen <= 2048u) {
                uint32_t newCap = curLen == 0
                    ? (newLen < 4u ? 4u : newLen)
                    : (da->header.extra * 2u > newLen ? da->header.extra * 2u : newLen);
                uint32_t daSz = static_cast<uint32_t>(
                    (sizeof(fast::DoubleArrayCell) + newCap * sizeof(double) + 7u) & ~7u);
                if (uint32_t newOff = fast::tryNurseryBump(fv_, daSz)) {
                  auto* nda = reinterpret_cast<fast::DoubleArrayCell*>(base + newOff);
                  nda->header.meta = fast::makeCellMeta(fast::kKindDoubleArray, 0, 0);
                  nda->header.extra = newCap;
                  nda->len = newLen;
                  nda->pad = 0;
                  auto* dst = reinterpret_cast<double*>(
                      base + newOff + sizeof(fast::DoubleArrayCell));
                  if (curLen > 0) {
                    std::memcpy(
                        dst,
                        base + cell->storage + sizeof(fast::DoubleArrayCell),
                        curLen * sizeof(double));
                  }
                  for (size_t i = 0; i < count; ++i) {
                    const uint64_t bits = fast::packDoubleRaw(elements[i].getNumber());
                    std::memcpy(&dst[curLen + i], &bits, sizeof(bits));
                  }
                  cell->storage = newOff;
                  cell->header.extra = newLen;
                  return newLen;
                }
              }
            } else if (curLen == 0 && arrInNursery && count <= 256u) {
              // Transition empty PackedDouble -> PackedValues directly in nursery.
              uint32_t packed[256];
              size_t i = 0;
              for (; i < count; ++i) {
                if (!fast::tryPackRawToSmallValueWithBump(
                        fv_, valueToRaw(elements[i]), packed[i])) {
                  break;
                }
              }
              if (i == count) {
                uint32_t newCap = count < 4u ? 4u : static_cast<uint32_t>(count);
                uint32_t svSz = static_cast<uint32_t>(
                    (sizeof(fast::SmallValueArrayCell) + newCap * 4u + 7u) & ~7u);
                if (uint32_t svOff = fast::tryNurseryBump(fv_, svSz)) {
                  auto* nsva = reinterpret_cast<fast::SmallValueArrayCell*>(base + svOff);
                  nsva->header.meta = fast::makeCellMeta(fast::kKindSmallValArray, 0, 0);
                  nsva->header.extra = newCap;
                  nsva->len = newLen;
                  nsva->pad = 0;
                  auto* dst = reinterpret_cast<uint32_t*>(
                      base + svOff + sizeof(fast::SmallValueArrayCell));
                  std::memcpy(dst, packed, count * sizeof(uint32_t));
                  for (uint32_t k = newLen; k < newCap; ++k) {
                    dst[k] = fast::kSvEmpty;
                  }
                  cell->header.meta =
                      fast::makeCellMeta(fast::kKindArray, 0, fast::kElemPackedValues);
                  cell->storage = svOff;
                  cell->header.extra = newLen;
                  return newLen;
                }
              }
            }
          }
        } else if (ek == fast::kElemPackedValues || ek == fast::kElemHoleyValues) {
          auto* sva =
              reinterpret_cast<fast::SmallValueArrayCell*>(base + cell->storage);
          if (sva->len == curLen) {
            if (newLen <= sva->header.extra) {
              bool inNursery = fast::isNurseryPtr(fv_, cell->storage);
              auto* dst = reinterpret_cast<uint32_t*>(
                  base + cell->storage + sizeof(fast::SmallValueArrayCell)) + curLen;
              size_t i = 0;
              for (; i < count; ++i) {
                uint32_t sv = 0;
                if (!fast::tryPackRawToSmallValueWithBump(
                        fv_, valueToRaw(elements[i]), sv)) {
                  break;
                }
                bool isPtr = (sv & fast::kStagMask) <= fast::kStagBoxedDouble ||
                    (sv & fast::kStagMask) == fast::kStagCell;
                if (isPtr && !inNursery) {
                  break;
                }
                dst[i] = sv;
              }
              if (i == count) {
                sva->len = newLen;
                cell->header.extra = newLen;
                return newLen;
              }
              for (size_t j = 0; j < i; ++j) {
                dst[j] = fast::kSvEmpty;
              }
            } else if (arrInNursery && newLen <= 2048u && count <= 256u) {
              uint32_t packed[256];
              size_t i = 0;
              for (; i < count; ++i) {
                if (!fast::tryPackRawToSmallValueWithBump(
                        fv_, valueToRaw(elements[i]), packed[i])) {
                  break;
                }
              }
              if (i == count) {
                uint32_t newCap = sva->header.extra * 2u > newLen
                    ? sva->header.extra * 2u
                    : newLen;
                uint32_t svSz = static_cast<uint32_t>(
                    (sizeof(fast::SmallValueArrayCell) + newCap * 4u + 7u) & ~7u);
                if (uint32_t svOff = fast::tryNurseryBump(fv_, svSz)) {
                  auto* nsva = reinterpret_cast<fast::SmallValueArrayCell*>(base + svOff);
                  nsva->header.meta = fast::makeCellMeta(fast::kKindSmallValArray, 0, 0);
                  nsva->header.extra = newCap;
                  nsva->len = newLen;
                  nsva->pad = 0;
                  auto* dst = reinterpret_cast<uint32_t*>(
                      base + svOff + sizeof(fast::SmallValueArrayCell));
                  if (curLen > 0) {
                    std::memcpy(
                        dst,
                        base + cell->storage + sizeof(fast::SmallValueArrayCell),
                        curLen * sizeof(uint32_t));
                  }
                  std::memcpy(dst + curLen, packed, count * sizeof(uint32_t));
                  for (uint32_t k = newLen; k < newCap; ++k) {
                    dst[k] = fast::kSvEmpty;
                  }
                  cell->storage = svOff;
                  cell->header.extra = newLen;
                  return newLen;
                }
              }
            }
          }
        }
      }
    }
  }

  size_t newLen = 0;
  IbexJsiError err{};
  uint32_t st = IBEX_JSI_OK;
  if (count <= 64) {
    uint64_t stackVals[64];
    for (size_t i = 0; i < count; ++i) {
      stackVals[i] = valueToRaw(elements[i]);
    }
    st = ibex_jsi_fast_array_push_raw(rt_, arrRaw, stackVals, count, &newLen, &err);
  } else {
    std::vector<uint64_t> rawVals(count);
    for (size_t i = 0; i < count; ++i) {
      rawVals[i] = valueToRaw(elements[i]);
    }
    st = ibex_jsi_fast_array_push_raw(
        rt_, arrRaw, rawVals.data(), count, &newLen, &err);
  }
  throwIfError(st, err);
  return newLen;
}

ArrayBuffer IbexRuntime::buffer(const TypedArray& typedArray) {
  const fast::CellHeader* hdr = objectCellHeader(typedArray);
  if (__builtin_expect(hdr != nullptr && hdr->kind() == fast::kKindTypedArray, 1)) {
    const auto* ta = reinterpret_cast<const fast::TypedArrayCell*>(hdr);
    if (__builtin_expect(ta->buffer != 0, 1)) {
      return makeRaw<ArrayBuffer>(fast::kPtagObject | static_cast<uint64_t>(ta->buffer));
    }
  }
  IbexJsiHandle h = 0;
  IbexJsiError err{};
  uint32_t st =
      ibex_jsi_typed_array_buffer(rt_, handleOf(typedArray), &h, &err);
  throwIfError(st, err);
  return makeExistingHandle<ArrayBuffer>(h);
}

size_t IbexRuntime::byteOffset(const TypedArray& typedArray) {
  const fast::CellHeader* hdr = objectCellHeader(typedArray);
  if (__builtin_expect(hdr != nullptr && hdr->kind() == fast::kKindTypedArray, 1)) {
    const auto* ta = reinterpret_cast<const fast::TypedArrayCell*>(hdr);
    if (__builtin_expect(fast::isTypedArrayAttachedFast(cageBase_, ta), 1)) {
      return ta->byte_offset;
    }
    if (!fast::isTypedArrayDetachedDirect(eptEntriesPtr_, eptLenPtr_, cageBase_, ta)) {
      return ta->byte_offset;
    }
    return 0;
  }
  return ibex_jsi_typed_array_byte_offset(rt_, handleOf(typedArray));
}

size_t IbexRuntime::byteLength(const TypedArray& typedArray) {
  const fast::CellHeader* hdr = objectCellHeader(typedArray);
  if (__builtin_expect(hdr != nullptr && hdr->kind() == fast::kKindTypedArray, 1)) {
    const auto* ta = reinterpret_cast<const fast::TypedArrayCell*>(hdr);
    const uint8_t* base = cageBase_;
    bool attached = fast::isTypedArrayAttachedFast(base, ta);
    if (__builtin_expect(!attached, 0)) {
      if (fast::isTypedArrayDetachedDirect(eptEntriesPtr_, eptLenPtr_, base, ta)) {
        return 0;
      }
    }
    if (__builtin_expect((ta->header.flags() & fast::kFlagTaAutoLen) == 0, 1)) {
      return ta->byte_len;
    }
    const auto* ab = reinterpret_cast<const fast::ArrayBufferCell*>(base + ta->buffer);
    size_t rem = ab->header.extra > ta->byte_offset ? (ab->header.extra - ta->byte_offset) : 0;
    size_t es = fast::typedArrayElemSize(ta->header.aux());
    return (rem / es) * es;
  }
  return ibex_jsi_typed_array_byte_length(rt_, handleOf(typedArray));
}

size_t IbexRuntime::length(const TypedArray& typedArray) {
  const fast::CellHeader* hdr = objectCellHeader(typedArray);
  if (__builtin_expect(hdr != nullptr && hdr->kind() == fast::kKindTypedArray, 1)) {
    const auto* ta = reinterpret_cast<const fast::TypedArrayCell*>(hdr);
    const uint8_t* base = cageBase_;
    bool attached = fast::isTypedArrayAttachedFast(base, ta);
    if (__builtin_expect(!attached, 0)) {
      if (fast::isTypedArrayDetachedDirect(eptEntriesPtr_, eptLenPtr_, base, ta)) {
        return 0;
      }
    }
    if (__builtin_expect((ta->header.flags() & fast::kFlagTaAutoLen) == 0, 1)) {
      return ta->header.extra;
    }
    const auto* ab = reinterpret_cast<const fast::ArrayBufferCell*>(base + ta->buffer);
    size_t rem = ab->header.extra > ta->byte_offset ? (ab->header.extra - ta->byte_offset) : 0;
    return rem / fast::typedArrayElemSize(ta->header.aux());
  }
  return ibex_jsi_typed_array_length(rt_, handleOf(typedArray));
}

Uint8Array IbexRuntime::createUint8Array(size_t length) {
  uint64_t raw = 0;
  IbexJsiError err{};
  uint32_t st = ibex_jsi_fast_uint8_array_create(rt_, length, &raw, &err);
  throwIfError(st, err);
  return makeRaw<Uint8Array>(raw);
}

Uint8Array IbexRuntime::createUint8Array(
    const ArrayBuffer& buffer,
    size_t offset,
    size_t length) {
  uint64_t abRaw = readPointerRaw(buffer);
  if (__builtin_expect((abRaw & fast::kPtagMask) == fast::kPtagObject, 1)) {
    uint32_t abOff = static_cast<uint32_t>(abRaw);
    const auto* hdr = reinterpret_cast<const fast::CellHeader*>(cageBase_ + abOff);
    uint32_t u8Proto = *fv_->uint8_array_proto_ptr;
    if (__builtin_expect(
            hdr->kind() == fast::kKindArrayBuffer &&
                (hdr->flags() & (fast::kFlagAbResizable | fast::kFlagAbShared)) == 0 &&
                u8Proto != 0 &&
                offset <= hdr->extra &&
                length <= static_cast<size_t>(hdr->extra) - offset,
            1)) {
      auto* ab = reinterpret_cast<fast::ArrayBufferCell*>(cageBase_ + abOff);
      bool attached = ab->ept_handle == 0 ||
          fast::resolveGcEptBufferDirect(eptEntriesPtr_, eptLenPtr_, ab->ept_handle, true) !=
              nullptr;
      if (__builtin_expect(attached, 1)) {
        if (uint32_t taOff = fast::tryNurseryBump(fv_, sizeof(fast::TypedArrayCell))) {
          uint16_t views = ab->header.aux();
          if (views < 0xffffu) {
            ab->header.meta = fast::makeCellMeta(
                fast::kKindArrayBuffer, ab->header.flags(), static_cast<uint16_t>(views + 1u));
          }
          auto* cell = reinterpret_cast<fast::TypedArrayCell*>(cageBase_ + taOff);
          cell->header.meta = fast::makeCellMeta(fast::kKindTypedArray, 0, 0);
          cell->header.extra = static_cast<uint32_t>(length);
          cell->buffer = abOff;
          cell->byte_offset = static_cast<uint32_t>(offset);
          cell->byte_len = static_cast<uint32_t>(length);
          cell->proto = u8Proto;
          cell->ept_handle = ab->ept_handle;
          cell->ept_pad = 0;
          cell->props = 0;
          cell->pad = 0;
          return makeRaw<Uint8Array>(fast::kPtagObject | static_cast<uint64_t>(taOff));
        }
      }
    }
  }
  uint64_t outRaw = 0;
  IbexJsiError err{};
  uint32_t st = ibex_jsi_fast_uint8_array_create_from_buffer_raw(
      rt_, abRaw, offset, length, &outRaw, &err);
  throwIfError(st, err);
  return makeRaw<Uint8Array>(outRaw);
}

__attribute__((noinline)) Value IbexRuntime::callManyArgs(
 uint64_t funcRaw,
 uint64_t thisRaw,
 const Value* args,
 size_t count) {
  uint64_t outRaw = fast::kEtagUndefined;
  IbexJsiError err{};
  uint32_t st = IBEX_JSI_OK;
  if (count <= 8) {
    uint64_t stackArgs[8];
    for (size_t i = 0; i < count; ++i) {
      stackArgs[i] = valueToRaw(args[i]);
    }
    st = ibex_jsi_fast_function_call_raw(
        rt_, funcRaw, thisRaw, stackArgs, count, &outRaw, &err);
  } else {
    std::vector<uint64_t> rawArgs(count);
    for (size_t i = 0; i < count; ++i) {
      rawArgs[i] = valueToRaw(args[i]);
    }
    st = ibex_jsi_fast_function_call_raw(
        rt_, funcRaw, thisRaw, rawArgs.data(), count, &outRaw, &err);
  }
  throwIfError(st, err);
  return fromRawValue(outRaw);
}

Value IbexRuntime::call(
 const Function& func,
 const Value& jsThis,
 const Value* args,
 size_t count) {
  uint64_t funcRaw = readPointerRaw(func);
  uint64_t thisRaw = __builtin_expect(jsThis.isUndefined(), 1)
      ? fast::kEtagUndefined
      : valueToRaw(jsThis);
  if (__builtin_expect(count > 3, 0)) {
    return callManyArgs(funcRaw, thisRaw, args, count);
  }
  uint64_t a0 = fast::kEtagUndefined;
  uint64_t a1 = fast::kEtagUndefined;
  uint64_t a2 = fast::kEtagUndefined;
  if (count >= 1) {
    a0 = valueToRaw(args[0]);
    if (count >= 2) {
      a1 = valueToRaw(args[1]);
      if (count == 3) {
        a2 = valueToRaw(args[2]);
      }
    }
  }
  uint64_t outRaw = fast::kEtagUndefined;
  IbexJsiError err{};
  uint32_t st = ibex_jsi_fast_function_call_raw3(
      rt_, funcRaw, thisRaw, a0, a1, a2, count, &outRaw, &err);
  if (__builtin_expect(st != IBEX_JSI_OK, 0)) {
    throwIfError(st, err);
  }
  return fromRawValue(outRaw);
}

Value IbexRuntime::callAsConstructor(
 const Function& func,
 const Value* args,
 size_t count) {
  uint64_t outRaw = fast::kEtagUndefined;
  IbexJsiError err{};
  uint64_t funcRaw = readPointerRaw(func);
  uint32_t st = IBEX_JSI_OK;
  if (count == 0) {
    st = ibex_jsi_fast_function_call_ctor_raw(
        rt_, funcRaw, nullptr, 0, &outRaw, &err);
  } else if (count <= 8) {
    uint64_t stackArgs[8];
    for (size_t i = 0; i < count; ++i) {
      stackArgs[i] = valueToRaw(args[i]);
    }
    st = ibex_jsi_fast_function_call_ctor_raw(
        rt_, funcRaw, stackArgs, count, &outRaw, &err);
  } else {
    std::vector<uint64_t> rawArgs(count);
    for (size_t i = 0; i < count; ++i) {
      rawArgs[i] = valueToRaw(args[i]);
    }
    st = ibex_jsi_fast_function_call_ctor_raw(
        rt_, funcRaw, rawArgs.data(), count, &outRaw, &err);
  }
  throwIfError(st, err);
  return fromRawValue(outRaw);
}

} // namespace facebook::ibex::detail
