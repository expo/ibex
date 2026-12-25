#include "IbexRuntimeInternal.h"

namespace facebook::ibex::detail {

Object IbexRuntime::createObject(std::shared_ptr<HostObject> ho) {
  auto* box = new HostObjectBox{this, std::move(ho), UINT32_MAX};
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
  Object obj = makeExistingHandle<Object>(h);
  registerFastHostObj(readPointerRaw(obj), box);
  return obj;
}

bool IbexRuntime::isHostObject(const Object& obj) const {
  const fast::CellHeader* hdr = objectCellHeader(obj);
  if (__builtin_expect(hdr != nullptr, 1)) {
    if (hdr->kind() != fast::kKindProxy ||
        (hdr->meta & fast::kFlagProxyHost) == 0 || hdr->extra != 0) {
      return false;
    }
    const auto* proxy = reinterpret_cast<const fast::ProxyCell*>(hdr);
    if (__builtin_expect(proxy->target != 0, 1)) {
      const uint8_t* tRaw = cageBase_ + proxy->target;
      const auto* tHdr = reinterpret_cast<const fast::CellHeader*>(tRaw);
      if (__builtin_expect(tHdr->kind() == fast::kKindObject && tHdr->aux() >= 1u, 1)) {
        uint32_t sv = 0;
        std::memcpy(&sv, tRaw + sizeof(fast::ObjectCell), sizeof(sv));
        if (__builtin_expect((sv & fast::kStagMask) == fast::kStagSmi, 1)) {
          int32_t idx = static_cast<int32_t>(sv) >> 3;
          if (idx >= 0) {
            uint32_t slotId = static_cast<uint32_t>(idx);
            if (__builtin_expect(
                    slotId < fastHostObjs_.size() && fastHostObjs_[slotId] != nullptr, 1)) {
              return true;
            }
          }
        }
      }
    }
  }
  return ibex_jsi_object_is_host(rt_, handleOf(obj));
}

std::shared_ptr<HostObject> IbexRuntime::getHostObject(const Object& obj) {
  const fast::CellHeader* hdr = objectCellHeader(obj);
  if (__builtin_expect(hdr != nullptr, 1)) {
    if (__builtin_expect(
            hdr->kind() != fast::kKindProxy ||
                (hdr->meta & fast::kFlagProxyHost) == 0 || hdr->extra != 0,
            0)) {
      throw JSINativeException("Object is not a HostObject");
    }
    const auto* proxy = reinterpret_cast<const fast::ProxyCell*>(hdr);
    if (__builtin_expect(proxy->target != 0, 1)) {
      const uint8_t* tRaw = cageBase_ + proxy->target;
      const auto* tHdr = reinterpret_cast<const fast::CellHeader*>(tRaw);
      if (__builtin_expect(tHdr->kind() == fast::kKindObject && tHdr->aux() >= 1u, 1)) {
        uint32_t sv = 0;
        std::memcpy(&sv, tRaw + sizeof(fast::ObjectCell), sizeof(sv));
        if (__builtin_expect((sv & fast::kStagMask) == fast::kStagSmi, 1)) {
          int32_t idx = static_cast<int32_t>(sv) >> 3;
          if (idx >= 0) {
            uint32_t slotId = static_cast<uint32_t>(idx);
            if (__builtin_expect(
                    slotId < fastHostObjs_.size() && fastHostObjs_[slotId] != nullptr, 1)) {
              return fastHostObjs_[slotId]->hostObject;
            }
          }
        }
      }
    }
  }
  void* raw = ibex_jsi_object_get_host_data(rt_, handleOf(obj));
  if (raw == nullptr) {
    throw JSINativeException("Object is not a HostObject");
  }
  return static_cast<HostObjectBox*>(raw)->hostObject;
}

bool IbexRuntime::isHostFunction(const Function& func) const {
  const fast::CellHeader* hdr = objectCellHeader(func);
  if (__builtin_expect(hdr != nullptr, 1)) {
    if (hdr->kind() != fast::kKindNativeFn ||
        hdr->extra != fast::kBuiltinInvokeExternalNative) {
      return false;
    }
    const auto* fn = reinterpret_cast<const fast::NativeFnCell*>(hdr);
    uint32_t boundCap = fn->bound_cap;
    if (__builtin_expect(
            (boundCap & 0x8000u) == 0 && (boundCap >> 16) == fastExtModId_, 1)) {
      uint32_t opId = boundCap & 0x7fffu;
      if (__builtin_expect(
              opId < fastHostFns_.size() && fastHostFns_[opId] != nullptr, 1)) {
        return true;
      }
    }
  }
  return ibex_jsi_function_is_host(rt_, handleOf(func));
}

HostFunctionType& IbexRuntime::getHostFunction(const Function& func) {
  const fast::CellHeader* hdr = objectCellHeader(func);
  if (__builtin_expect(hdr != nullptr, 1)) {
    if (__builtin_expect(
            hdr->kind() != fast::kKindNativeFn ||
                hdr->extra != fast::kBuiltinInvokeExternalNative,
            0)) {
      throw JSINativeException("Function is not a HostFunction");
    }
    const auto* fn = reinterpret_cast<const fast::NativeFnCell*>(hdr);
    uint32_t boundCap = fn->bound_cap;
    if (__builtin_expect(
            (boundCap & 0x8000u) == 0 && (boundCap >> 16) == fastExtModId_, 1)) {
      uint32_t opId = boundCap & 0x7fffu;
      if (__builtin_expect(
              opId < fastHostFns_.size() && fastHostFns_[opId] != nullptr, 1)) {
        return fastHostFns_[opId]->func;
      }
    }
  }
  void* raw = ibex_jsi_function_get_host_data(rt_, handleOf(func));
  if (raw == nullptr) {
    throw JSINativeException("Function is not a HostFunction");
  }
  return static_cast<HostFunctionBox*>(raw)->func;
}

bool IbexRuntime::tryLookupNativeStateFast(
    uint64_t objRaw,
    bool& outHas,
    void*& outPtr) const noexcept {
  if (__builtin_expect((objRaw & fast::kPtagMask) != fast::kPtagObject, 0)) {
    outHas = false;
    outPtr = nullptr;
    return true;
  }
  const uint8_t* base = cageBase_;
  const uint8_t* cellRaw = base + static_cast<uint32_t>(objRaw);
  const auto* hdr = reinterpret_cast<const fast::CellHeader*>(cellRaw);
  uint8_t kind = hdr->kind();
  if (__builtin_expect(kind == fast::kKindObject, 1)) {
    uint32_t shapeId = hdr->extra;
    if (__builtin_expect(shapeId == fv_->default_obj_shape, 0)) {
      outHas = false;
      outPtr = nullptr;
      return true;
    }
    const NativeStateShapeCacheEntry& ce = nativeStateShapeCache_[hashShapeId(shapeId)];
    if (__builtin_expect(shapeId == 0 || ce.shapeId != shapeId, 0)) {
      return false;
    }
    if (ce.slot == UINT32_MAX) {
      outHas = false;
      outPtr = nullptr;
      return true;
    }
    uint32_t pairSv = fast::readObjectSlotSv(
        base, reinterpret_cast<const fast::ObjectCell*>(cellRaw), ce.slot);
    if (__builtin_expect((pairSv & fast::kStagMask) != fast::kStagObject, 0)) {
      return false;
    }
    const auto* arr =
        reinterpret_cast<const fast::ArrayCell*>(base + (pairSv & ~fast::kStagMask));
    if (__builtin_expect(
            arr->header.kind() != fast::kKindArray ||
                arr->header.aux() != fast::kElemPackedValues ||
                arr->header.extra < 1u || arr->storage == 0,
            0)) {
      return false;
    }
    const auto* sva = reinterpret_cast<const fast::SmallValueArrayCell*>(base + arr->storage);
    if (__builtin_expect(sva->len < 1u, 0)) {
      return false;
    }
    uint32_t capSv = *reinterpret_cast<const uint32_t*>(
        base + arr->storage + sizeof(fast::SmallValueArrayCell));
    if (__builtin_expect((capSv & fast::kStagMask) != fast::kStagObject, 0)) {
      return false;
    }
    const auto* fn =
        reinterpret_cast<const fast::NativeFnCell*>(base + (capSv & ~fast::kStagMask));
    if (__builtin_expect(
            fn->header.kind() != fast::kKindNativeFn ||
                fn->header.extra != fast::kBuiltinInvokeHostCap,
            0)) {
      return false;
    }
    uint16_t genTag = fn->header.aux();
    uint32_t capSlot = fn->bound_cap;
    size_t slotsLen = *fv_->native_state_slots_len_ptr;
    if (__builtin_expect(genTag == 0 || capSlot >= slotsLen, 0)) {
      return false;
    }
    const auto* slots =
        static_cast<const fast::FastNativeStateEntry*>(*fv_->native_state_slots_ptr);
    const fast::FastNativeStateEntry& entry = slots[capSlot];
    if (__builtin_expect(entry.gen_tag != genTag, 0)) {
      return false;
    }
    outHas = true;
    outPtr = entry.ptr;
    return true;
  }
  if (kind == fast::kKindProxy || *fv_->fallback_native_state_count_ptr == 0) {
    outHas = false;
    outPtr = nullptr;
    return true;
  }
  return false;
}

__attribute__((noinline)) bool IbexRuntime::lookupNativeStateSlow(
    uint64_t objRaw,
    void*& outPtr) {
  uint32_t cacheShape = 0;
  uint32_t cacheSlot = UINT32_MAX;
  bool has = ibex_jsi_fast_native_state_lookup_raw(
      rt_, objRaw, &outPtr, &cacheShape, &cacheSlot);
  if (cacheShape != 0) {
    NativeStateShapeCacheEntry& ce = nativeStateShapeCache_[hashShapeId(cacheShape)];
    ce.shapeId = cacheShape;
    ce.slot = cacheSlot;
  }
  return has;
}

bool IbexRuntime::hasNativeState(const Object& obj) {
  uint64_t objRaw = readPointerRaw(obj);
  bool has = false;
  void* ptr = nullptr;
  if (__builtin_expect(tryLookupNativeStateFast(objRaw, has, ptr), 1)) {
    return has;
  }
  return lookupNativeStateSlow(objRaw, ptr);
}

std::shared_ptr<NativeState> IbexRuntime::getNativeState(const Object& obj) {
  uint64_t objRaw = readPointerRaw(obj);
  bool has = false;
  void* raw = nullptr;
  if (__builtin_expect(!tryLookupNativeStateFast(objRaw, has, raw), 0)) {
    lookupNativeStateSlow(objRaw, raw);
  }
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

Function IbexRuntime::createFunctionFromHostFunction(
    const PropNameID& name,
    unsigned int paramCount,
    HostFunctionType func) {
  auto* box = new HostFunctionBox{this, std::move(func)};
  IbexJsiError err{};
  const auto* np = pointerOf(name);
  if (__builtin_expect(
          np != nullptr && np->rawValue == fast::kEtagUndefined && np->cachedAtom != 0, 1)) {
    uint64_t raw = 0;
    uint32_t st = ibex_jsi_fast_host_function_create_atom_raw(
        rt_,
        np->cachedAtom,
        paramCount,
        box,
        &IbexRuntime::hostFunctionCallTrampoline,
        &destroyHostFunctionBox,
        &raw,
        &err);
    if (st != IBEX_JSI_OK) {
      delete box;
      throwIfError(st, err);
    }
    registerFastHostFn(raw, box);
    return makeRaw<Function>(raw);
  }
  IbexJsiHandle h = 0;
  uint32_t st = ibex_jsi_host_function_create(
      rt_,
      handleOf(name),
      paramCount,
      box,
      &IbexRuntime::hostFunctionCallTrampoline,
      &destroyHostFunctionBox,
      &h,
      &err);
  if (st != IBEX_JSI_OK) {
    delete box;
    throwIfError(st, err);
  }
  Function fn = makeExistingHandle<Function>(h);
  registerFastHostFn(readPointerRaw(fn), box);
  return fn;
}

__attribute__((noinline)) void IbexRuntime::handleFastExtJsError(
    IbexRuntime* rt,
    const JSError& e) {
  IbexJsiValue jsVal = rt->toOwnedCValue(e.value());
  ibex_jsi_record_fast_ext_js_error(rt->rt_, jsVal);
}

__attribute__((noinline)) void IbexRuntime::handleFastExtStdError(
    IbexRuntime* rt,
    const std::exception& e) {
  std::string msg = std::string("Exception in HostFunction: ") + e.what();
  ibex_jsi_record_fast_ext_native_error(rt->rt_, msg.data(), msg.size());
}

__attribute__((noinline)) void IbexRuntime::handleFastExtUnknownError(
    IbexRuntime* rt) {
  static constexpr const char kUnknown[] = "Exception in HostFunction: <unknown>";
  ibex_jsi_record_fast_ext_native_error(rt->rt_, kUnknown, sizeof(kUnknown) - 1);
}

__attribute__((noinline)) uint64_t IbexRuntime::invokeFastExtManyArgs(
    IbexRuntime* rt,
    HostFunctionBox* box,
    const Value& cppThis,
    const uint64_t* args,
    uint32_t argc,
    size_t depth) {
  FastArgSlot* argSlots = &rt->fastCallArgs_[depth * 8];
  size_t cbBase = depth * HandlePool::kCbSlotsPerFrame;
  uint32_t writtenMask = 0;
  for (uint32_t i = 0; i < argc; ++i) {
    rt->writeFastArgSlot(argSlots[i], args[i], cbBase + 1 + i, writtenMask, 1u << i);
  }
  FastArgSlot retSlot;
  try {
    new (&retSlot.v) Value(box->func(*rt, cppThis, &argSlots[0].v, argc));
  } catch (...) {
    uint32_t m = writtenMask;
    while (m != 0u) {
      uint32_t bit = static_cast<uint32_t>(__builtin_ctz(m));
      rt->pool_->cbBorrowedNodes_[cbBase + 1 + bit].rawValue = fast::kEtagUndefined;
      m &= m - 1u;
    }
    throw;
  }
  uint32_t m = writtenMask;
  while (m != 0u) {
    uint32_t bit = static_cast<uint32_t>(__builtin_ctz(m));
    rt->pool_->cbBorrowedNodes_[cbBase + 1 + bit].rawValue = fast::kEtagUndefined;
    m &= m - 1u;
  }
  return rt->extractAndDestroyFastRet(retSlot);
}

uint64_t IbexRuntime::fastExtCall(
    void* ctx,
    void* vm_state,
    uint32_t bound_cap,
    uint64_t this_raw,
    const uint64_t* args,
    uint32_t argc,
    int32_t* out_status) {
  auto* rt = static_cast<IbexRuntime*>(ctx);
  uint32_t opId = bound_cap & 0x7fffu;
  if (__builtin_expect(
          (bound_cap >> 16) != rt->fastExtModId_ ||
              opId >= rt->fastHostFns_.size() ||
              argc > 8u,
          0)) {
    *out_status = 1;
    return fast::kEtagUndefined;
  }
  HostFunctionBox* box = rt->fastHostFns_[opId];
  const IbexJsiFastView* fv = rt->fv_;
  if (__builtin_expect(box == nullptr, 0)) {
    *out_status = 1;
    return fast::kEtagUndefined;
  }
  const Value* cppThis = nullptr;
  bool needThisFrame = false;
  if (this_raw == fast::kEtagUndefined) {
    cppThis = &rt->undefinedValue_;
  } else if (this_raw == (fast::kPtagObject | static_cast<uint64_t>(*fv->global_obj_ptr))) {
    cppThis = &rt->borrowedGlobalValue_;
  } else {
    needThisFrame = true;
  }

  bool needCbFrame = needThisFrame || argc > 0u;
  size_t depth = 0;
  size_t cbBase = 0;
  uint32_t thisWrittenMask = 0;
  if (needCbFrame) {
    depth = *fv->cb_depth_ptr;
    if (__builtin_expect(depth >= HandlePool::kCbMaxDepth, 0)) {
      *out_status = 1;
      return fast::kEtagUndefined;
    }
    *fv->cb_depth_ptr = depth + 1;
    cbBase = depth * HandlePool::kCbSlotsPerFrame;
    if (needThisFrame) {
      FastArgSlot& thisSlot = rt->fastCallThis_[depth];
      if (__builtin_expect((this_raw & fast::kPtagMask) == fast::kPtagObject, 1)) {
        IbexPointerValue* sp = &rt->pool_->cbBorrowedNodes_[cbBase];
        sp->rawValue = this_raw;
        thisWrittenMask = 1u;
        new (&thisSlot.v) Value(make<Object>(sp));
      } else {
        rt->writeFastArgSlot(thisSlot, this_raw, cbBase, thisWrittenMask, 1u);
      }
      cppThis = &thisSlot.v;
    }
  }

  *fv->heap_nursery_ptr_ptr = *fv->nursery_ptr_ptr;
  void* prevVm = *fv->active_vm_ptr;
  *fv->active_vm_ptr = *static_cast<void* const*>(vm_state);

  auto releaseThisFrame = [&]() noexcept {
    if (needCbFrame) {
      if (thisWrittenMask != 0u) {
        rt->pool_->cbBorrowedNodes_[cbBase].rawValue = fast::kEtagUndefined;
      }
      *fv->cb_depth_ptr = depth;
    }
  };

  uint64_t retRaw = fast::kEtagUndefined;
  try {
    if (argc == 0u) {
      FastArgSlot retSlot;
      new (&retSlot.v) Value(box->func(*rt, *cppThis, nullptr, 0));
      retRaw = rt->extractAndDestroyFastRet(retSlot);
    } else if (__builtin_expect(argc <= 2u, 1)) {
      FastArgSlot* argSlots = &rt->fastCallArgs_[depth * 8];
      uint32_t writtenMask = 0;
      rt->writeFastArgSlot(argSlots[0], args[0], cbBase + 1, writtenMask, 1u);
      if (argc == 2u) {
        rt->writeFastArgSlot(argSlots[1], args[1], cbBase + 2, writtenMask, 2u);
      }
      FastArgSlot retSlot;
      try {
        new (&retSlot.v) Value(box->func(*rt, *cppThis, &argSlots[0].v, argc));
      } catch (...) {
        if (writtenMask & 1u) rt->pool_->cbBorrowedNodes_[cbBase + 1].rawValue = fast::kEtagUndefined;
        if (writtenMask & 2u) rt->pool_->cbBorrowedNodes_[cbBase + 2].rawValue = fast::kEtagUndefined;
        throw;
      }
      if (writtenMask & 1u) rt->pool_->cbBorrowedNodes_[cbBase + 1].rawValue = fast::kEtagUndefined;
      if (writtenMask & 2u) rt->pool_->cbBorrowedNodes_[cbBase + 2].rawValue = fast::kEtagUndefined;
      retRaw = rt->extractAndDestroyFastRet(retSlot);
    } else {
      retRaw = invokeFastExtManyArgs(rt, box, *cppThis, args, argc, depth);
    }
    releaseThisFrame();
  } catch (const JSError& e) {
    releaseThisFrame();
    handleFastExtJsError(rt, e);
    *fv->active_vm_ptr = prevVm;
    *out_status = 0;
    return fast::kEtagUndefined;
  } catch (const std::exception& e) {
    releaseThisFrame();
    handleFastExtStdError(rt, e);
    *fv->active_vm_ptr = prevVm;
    *out_status = 0;
    return fast::kEtagUndefined;
  } catch (...) {
    releaseThisFrame();
    handleFastExtUnknownError(rt);
    *fv->active_vm_ptr = prevVm;
    *out_status = 0;
    return fast::kEtagUndefined;
  }

  *fv->nursery_ptr_ptr = *fv->heap_nursery_ptr_ptr;
  if (__builtin_expect(
          *fv->heap_oom_ptr || *fv->heap_corrupt_ptr ||
              *fv->atoms_oom_ptr || *fv->remembered_overflow_ptr,
          0)) {
    if (ibex_jsi_finish_fast_ext_slow(rt->rt_)) {
      retRaw = fast::kEtagUndefined;
    }
  }
  *fv->active_vm_ptr = prevVm;
  *out_status = 0;
  return retRaw;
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

} // namespace facebook::ibex::detail
