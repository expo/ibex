/* Last part of `lean.h`: calls, builtins, iterators and entries. */
/* `ln_call_slow` reaches everything outside this unit through the frame of the outermost entry. */
#define LN_MAX_ARGS 16u
LN_COLD_NI uint32_t ln_call_slow(LRoot *top, uint32_t cv, uint32_t tv, const uint32_t *args, uint32_t argc) {
    LN_VM;
    ENTER();
    uint64_t wide[LN_MAX_ARGS];
    for (uint32_t i = 0; i < argc; i++) wide[i] = UNP(args[i]);
    return ln_call_wide(UNP(cv), UNP(tv), wide, argc);
}
LN_IN uint32_t ln_arg(const uint32_t *args, uint32_t argc, uint32_t i) { return i < argc ? args[i] : SV_UNDEFINED; }
LN_NI uint32_t ln_native_wide(LRoot *top, uint32_t cv, uint32_t tv, const uint32_t *args, uint32_t argc);
/* Builtins that need neither a frame nor wide values. SV_EMPTY means that nothing has happened. */
LN_IN uint32_t ln_simple(VmState *vm, uint32_t bid, uint32_t tv, uint32_t a0, uint32_t a1, uint32_t argc) {
    uint8_t *cage = LN_CAGE;
    switch (bid) {
    case BID_FUNCTION_CALL:
        if (argc != 2u || TAG(tv) != 0 || (LH(tv) & UINT64_C(0xffffffff000000ff)) != (CELL_NATIVE_FN | ((uint64_t)BID_OBJECT_PROTO_HAS_OWN << 32))) return SV_EMPTY;
        return lq_own(a0, a1);
    case BID_OBJECT_PROTO_HAS_OWN: return argc != 0 ? lq_own(tv, a0) : SV_EMPTY;
    case BID_OBJECT_HAS_OWN: return argc == 2u ? lq_own(a0, a1) : SV_EMPTY;
    case BID_OBJECT_IS: {
        uint32_t a = TAG(a0), b = TAG(a1);
        if (argc < 2u) return SV_EMPTY;
        if (a0 == a1) return SV_TRUE;
        if (((0x18u >> a) & (0x18u >> b) & 1u) != 0) return a == STAG_SMI && b == STAG_SMI ? SV_FALSE : SV_EMPTY;
        return a != b || (a != STAG_STRING && a != STAG_BIGINT) ? SV_FALSE : SV_EMPTY;
    }
    case BID_STRING_CHAR_CODE_AT: {
        const uint8_t *data;
        uint32_t i = a0 >> 3, units, bytes;
        if (argc == 0 || (a0 & 0x80000007u) != STAG_SMI || TAG(tv) != STAG_STRING
            || !str_raw_view(vm, cage, cage + (tv & ~7u), (uint32_t)LH(tv & ~7u), &data, &units, &bytes) || i >= units) return SV_EMPTY;
        return SMI(LH(tv & ~7u) & FLAG_TWO_BYTE ? rd_u16(data + i * 2u) : data[i]);
    }
    case BID_MATH_IMUL: {
        int32_t p, q;
        if (argc < 2u || !ln_i32(cage, a0, &p) || !ln_i32(cage, a1, &q)) return SV_EMPTY;
        return ln_int(vm, (int32_t)((uint32_t)p * (uint32_t)q));
    }
    case BID_MATH_CLZ32: { int32_t p; return argc != 0 && ln_i32(cage, a0, &p) ? SMI(p == 0 ? 32 : __builtin_clz((uint32_t)p)) : SV_EMPTY; }
    case BID_MATH_FLOOR: case BID_MATH_CEIL: case BID_MATH_ROUND: case BID_MATH_TRUNC: {
        double d;
        if (argc == 0 || !ln_f64(cage, a0, &d) || !(d >= 0.0 && d < 268435454.0) || f64_to_u64(d) >> 63) return SV_EMPTY;
        int32_t i = (int32_t)d;
        return SMI(bid == BID_MATH_CEIL ? i + (d > i) : bid == BID_MATH_ROUND ? i + (d - i >= 0.5) : i);
    }
    case BID_MATH_MAX: return argc == 2u && SMI2(a0, a1) ? ((int32_t)a0 > (int32_t)a1 ? a0 : a1) : SV_EMPTY;
    case BID_MATH_MIN: return argc == 2u && SMI2(a0, a1) ? ((int32_t)a0 < (int32_t)a1 ? a0 : a1) : SV_EMPTY;
    case BID_ARRAY_PUSH: return argc == 1u && ln_kind(cage, tv, CELL_ARRAY) ? lq_push(tv, a0) : SV_EMPTY;
    case BID_ARRAY_IS_ARRAY: return ln_is_array(vm, a0);
    default: return SV_EMPTY;
    }
}
/* Call closure `cv` with the elements of a packed array. 0 leaves the call to the runtime, which charges for every
 * element, also of a class or when the array has another prototype. */
LN_IN int ln_spread(VmState *vm, LRoot *top, uint32_t cv, uint32_t tv, uint32_t list, uint32_t *out) {
    const uint8_t *cage = LN_CAGE;
    if (TAG(cv) != 0 || (uint8_t)LH(cv) != CELL_CLOSURE || LF(cv + OFF_CL_MOD_ID) != vm->cur_module_id || (ln_tab[LH(cv) >> 32].flags & FUNC_FLAG_CLASS_CTOR) || TAG(list) != 0) return 0;
    uint64_t h = LH(list);
    uint32_t st = LF(list + OFF_ARR_STORAGE), kind = (uint32_t)h >> 16, n = (uint32_t)(h >> 32);
    if ((h & (0xffu | FLAG_ARRAY_HAS_INDEX_PROPS)) != CELL_ARRAY || LF(list + OFF_ARR_PROTO) != vm->array_proto || LF(list + OFF_ARR_PROPS) != 0 || n > LN_MAX_ARGS) return 0;
    if (n != 0 && (kind > 2u || st == 0 || n > LF(st + OFF_SVA_LEN))) return 0;
    if (n != 0 && kind == 0) {
        LRoot *held = top + n;
        held[0].v = cv; held[1].v = tv; held[2].v = list;
        for (uint32_t i = 0; i < n; i++) top[i].v = SV_UNDEFINED;
        for (uint32_t i = 0; i < n; i++) {
            /* Making the number can collect, which moves all of these. */
            uint32_t v = ln_box(held + 3, u64_to_f64(LW(LF(held[2].v + OFF_ARR_STORAGE) + OFF_SVA_SLOTS + i * 8u)));
            if (UNLIKELY(v == SV_EMPTY)) { *out = v; return 1; }
            top[i].v = v;
        }
        cv = held[0].v; tv = held[1].v;
    } else {
        for (uint32_t i = 0; i < n; i++) if ((top[i].v = LF(st + OFF_SVA_SLOTS + i * 4u)) == SV_EMPTY) return 0;
    }
    *out = ln_calln(top + n, cv, tv, &top->v, n);
    return 1;
}
LN_NI uint32_t ln_in(LRoot *top, uint32_t k, uint32_t o);
/* @ref LLP 0024#246-arguments-callbacks-and-text — `ibex_try_array_hof_fast` keeps every other case.
 * Array methods with a compiled callback: `ibex_try_array_hof_fast` without frames. SV_EMPTY without an
 * exception means that nothing has happened. Every callback starts from an uncharged entry, as it does there. */
LN_NI uint32_t ln_each(LRoot *top, uint32_t bid, uint32_t arr, const uint32_t *args, uint32_t argc) {
    LN_VM;
    uint32_t cb = args[0], n, fills = bid == BID_ARRAY_MAP, keeps = bid == BID_ARRAY_FILTER, folds = bid == BID_ARRAY_REDUCE, p, holes = 0;
    if (TAG(arr) != 0 || TAG(cb) != 0 || (uint8_t)LH(cb) != CELL_CLOSURE || LF(cb + OFF_CL_MOD_ID) != vm->cur_module_id || !ln_clean(vm, arr)
        || LF(arr + OFF_ARR_PROPS) != 0 || (LH(arr) & FLAG_ARRAY_HAS_INDEX_PROPS) || (uint32_t)LH(arr) >> 16 > 2u || (folds && argc < 2u)) return SV_EMPTY;
    const LEntry *f = &ln_tab[LH(cb) >> 32];
    n = (uint32_t)(LH(arr) >> 32);
    if (n == 0 || n > 256u || f->fn == NULL || (f->flags & FUNC_FLAG_CLASS_CTOR) || f->params > 4u || f->rest) return SV_EMPTY;
    top[0].v = arr; top[1].v = cb; top[2].v = folds || argc < 2u ? SV_UNDEFINED : args[1]; top[3].v = folds ? args[1] : SV_UNDEFINED; top[4].v = 0;
    if (fills || keeps) {
        if (!ln_species(vm) || (p = ln_bump(vm, LN_ARRAY_SIZE(LN_ARRAY_CAP(n)))) == 0) return SV_EMPTY;
        uint32_t out = top[3].v = ln_make_array(vm, p, NULL, 0, LN_ARRAY_CAP(n));
        if (fills) { LF(p + OFF_SVA_LEN) = n; LH(out) = CELL_ARRAY | (2u << 16) | ((uint64_t)n << 32); }
    }
    LRoot *next = top + 5;
    for (uint32_t i = 0; i < n; i++) {
        uint32_t v, r, st;
        arr = top[0].v;
        uint64_t h = LH(arr);
        if (LIKELY((h & (0xffu | FLAG_ARRAY_HAS_INDEX_PROPS)) == CELL_ARRAY && LF(arr + OFF_ARR_PROPS) == 0 && i < h >> 32 && (st = LF(arr + OFF_ARR_STORAGE)) != 0 && i < LF(st + OFF_SVA_LEN)
            && (v = (uint16_t)(h >> 16) != 0 ? LF(st + OFF_SVA_SLOTS + i * 4u) : ln_small(vm, u64_to_f64(LW(st + OFF_SVA_SLOTS + i * 8u)))) != SV_EMPTY)) {}
        else {
            if (bid != BID_ARRAY_FIND) {
                r = ln_in(next, SMI(i), arr);
                if (r == SV_EMPTY) return r;
                if (r == SV_FALSE) { holes = 1; continue; }
            }
            if ((v = ln_gbv(next, top[0].v, SMI(i))) == SV_EMPTY) return v;
        }
        top[4].v = v;
        vm->fuel_budget_left++;
        r = folds ? f->fn(next, top[1].v, SV_UNDEFINED, top[3].v, v, SMI(i), top[0].v) : f->fn(next, top[1].v, top[2].v, v, SMI(i), top[0].v, SV_UNDEFINED);
        if (UNLIKELY(r == SV_EMPTY)) return r;
        if (folds) top[3].v = r;
        else if (fills) { st = LF(top[3].v + OFF_ARR_STORAGE); LF(st + OFF_SVA_SLOTS + i * 4u) = r; ln_wb(vm, st, LH(st), r); }
        else if (bid != BID_ARRAY_FOR_EACH && ln_truthy(vm, r, 1, 1, 1) == (bid != BID_ARRAY_EVERY)) {
            if (!keeps) return bid == BID_ARRAY_FIND ? top[4].v : bid == BID_ARRAY_SOME ? SV_TRUE : SV_FALSE;
            if (ln_push(next, top[3].v, top[4].v) == SV_EMPTY) return SV_EMPTY;
        }
    }
    if (fills && !holes) LH(top[3].v) = CELL_ARRAY | (1u << 16) | (LH(top[3].v) & 0xff00u) | ((uint64_t)n << 32);
    return bid == BID_ARRAY_SOME || bid == BID_ARRAY_EVERY ? SVB(bid == BID_ARRAY_EVERY) : top[3].v;
}
extern void ibex_slow_coll_cursor_resync(VmState *vm, uint64_t iter);
/* `forEach` of a collection with a compiled callback, in the same way: `ibex_try_coll_foreach_fast` without frames. */
LN_NI uint32_t ln_each_entry(LRoot *top, uint32_t map, uint32_t o, uint32_t cb, uint32_t self) {
    LN_VM;
    uint32_t it, st, at, k;
    LFn f = ln_quickly(vm, cb);
    if (f == NULL || !ln_kind(cage, o, map ? CELL_MAP : CELL_SET)) return SV_EMPTY;
    if (LH(o) >> 32 == 0) return SV_UNDEFINED;
    if ((st = LF(o + OFF_COLL_ENTRIES)) == 0 || vm->iter_obj_shape == 0 || (it = ln_bump(vm, 32u)) == 0) return SV_EMPTY;
    /* The position is in an iterator, for the collector and for whatever moves the entries. */
    LH(it) = CELL_OBJECT | 4u << 16 | (uint64_t)vm->iter_obj_shape << 32;
    LW(it + 8u) = (uint64_t)vm->iter_protos[map ? 1u : 2u] << 32;
    LF(it + OFF_OBJ_SLOTS) = o; LF(it + OFF_OBJ_SLOTS + 4u) = SMI(0);
    LF(it + OFF_OBJ_SLOTS + 8u) = SMI(map ? 6 : 7); LF(it + OFF_OBJ_SLOTS + 12u) = st | STAG_CELL;
    LH(o) |= FLAG_COLL_HAS_ITER;
    top[0].v = it; top[1].v = cb; top[2].v = self;
    for (;;) {
        it = top[0].v; o = LF(it + OFF_OBJ_SLOTS);
        if ((st = LF(o + OFF_COLL_ENTRIES)) == 0) break;
        if (UNLIKELY(LF(it + OFF_OBJ_SLOTS + 12u) != (st | STAG_CELL))) {
            ibex_slow_coll_cursor_resync(vm, UNP(it));
            if (LF(it + OFF_OBJ_SLOTS + 12u) != (st | STAG_CELL)) break;
        }
        uint32_t i = LF(it + OFF_OBJ_SLOTS + 4u) >> 3;
        if ((i + 1u) << map > LF(st + OFF_SVA_LEN)) break;
        LF(it + OFF_OBJ_SLOTS + 4u) = SMI(i + 1u);
        at = st + OFF_SVA_SLOTS + (i << map) * 4u;
        if ((k = LF(at)) == SV_EMPTY) continue;
        vm->fuel_budget_left++;
        if (UNLIKELY(f(top + 3, top[1].v, top[2].v, LF(at + map * 4u), k, o, SV_UNDEFINED) == SV_EMPTY)) return SV_EMPTY;
    }
    return SV_UNDEFINED;
}
extern double ibex_slow_to_number_raw(VmState *vm, uint64_t v) IBEX_COLD;
/* 2 is an exception. The snapshot of the array starts at `top[2]`. */
LN_IN uint32_t ln_sort_less(VmState *vm, LRoot *top, LRoot *next, const LEntry *f, uint32_t a, uint32_t b) {
    vm->fuel_budget_left++;
    uint32_t r = f->fn(next, top[1].v, SV_UNDEFINED, top[2u + a].v, top[2u + b].v, SV_UNDEFINED, SV_UNDEFINED);
    if (LIKELY(TAG(r) == STAG_SMI)) return r >> 31;
    if (r == SV_EMPTY) return 2;
    if (TAG(r) == STAG_IMMEDIATE) return 0;
    double d;
    if (ln_f64(LN_CAGE, r, &d)) return d < 0.0;
    vm->lean_sp = &next->v;
    d = ibex_slow_to_number_raw(vm, UNP(r));
    return vm->status == DISPATCH_OK ? d < 0.0 : 2u;
}
/* `ibex_try_array_sort_fast` without frames, with its order of comparisons. It moves positions of the
 * snapshot, so values stay in root slots. SV_EMPTY without an exception means that nothing has happened. */
LN_NI uint32_t ln_sort(LRoot *top, uint32_t arr, uint32_t cb) {
    LN_VM;
    enum { RUN = 64, MAX = 256 };
    if (TAG(arr) != 0 || TAG(cb) != 0 || (uint8_t)LH(cb) != CELL_CLOSURE || LF(cb + OFF_CL_MOD_ID) != vm->cur_module_id) return SV_EMPTY;
    const LEntry *f = &ln_tab[LH(cb) >> 32];
    const FuncExecMeta *meta = &vm->funcs[LH(cb) >> 32];
    uint64_t h = LH(arr), sorted;
    const uint64_t mask = UINT64_C(0xffff00ff) | FLAG_FROZEN | FLAG_ARRAY_HAS_INDEX_PROPS;
    uint32_t n = (uint32_t)(h >> 32), st = (uint8_t)h == CELL_ARRAY ? LF(arr + OFF_ARR_STORAGE) : 0;
    if ((h & mask) != (CELL_ARRAY | (1u << 16)) || LF(arr + OFF_ARR_PROPS) != 0 || n < 2u || n > MAX || st == 0 || n > LF(st + OFF_SVA_LEN)
        || f->fn == NULL || (f->flags & FUNC_FLAG_CLASS_CTOR) || f->params > 4u || f->rest) return SV_EMPTY;
    uint32_t budget = vm->fuel_budget_left;
    int spec = ibex_try_array_sort_specialized_fast(vm, cage, vm->fp, vm->cur_ip, meta, 1u, n, st, UNP(arr), &budget, &sorted);
    vm->fuel_budget_left = budget;
    if (spec == 1) return arr;
    if (spec < 0) return SV_EMPTY;
    for (uint32_t i = 0; i < n; i++) if ((top[2u + i].v = LF(st + OFF_SVA_SLOTS + i * 4u)) == SV_EMPTY || top[2u + i].v == SV_UNDEFINED) return SV_EMPTY;
    top[0].v = arr; top[1].v = cb;
    LRoot *next = &top[2u + n];
    uint16_t a[MAX], b[MAX], *src = a, *dst = b;
    for (uint32_t start = 0; start < n; start += RUN) {
        uint32_t count = n - start < RUN ? n - start : RUN, done = 1, down = 0, less;
        if (count >= 8u) {
            if ((down = ln_sort_less(vm, top, next, f, start + 1u, start)) == 2u) return SV_EMPTY;
            for (done = 2; done < count; done++) {
                if ((less = ln_sort_less(vm, top, next, f, start + done, start + done - 1u)) == 2u) return SV_EMPTY;
                if (less != down) break;
            }
        }
        uint16_t *order = a + start;
        for (uint32_t i = 0; i < done; i++) order[i] = (uint16_t)(start + (down ? done - 1u - i : i));
        for (uint32_t i = done; i < count; i++) {
            uint32_t lo = 0, hi = i;
            while (lo < hi) {
                uint32_t mid = (lo + hi) / 2u;
                if ((less = ln_sort_less(vm, top, next, f, start + i, order[mid])) == 2u) return SV_EMPTY;
                if (less) hi = mid; else lo = mid + 1u;
            }
            memmove(order + lo + 1u, order + lo, (i - lo) * sizeof *order);
            order[lo] = (uint16_t)(start + i);
        }
    }
    for (uint32_t width = RUN; width < n; width *= 2u) {
        for (uint32_t left = 0; left < n; left += width * 2u) {
            uint32_t mid = left + width < n ? left + width : n, right = mid + width < n ? mid + width : n, i = left, j = mid, k = left, less = 0;
            if (mid < right && (less = ln_sort_less(vm, top, next, f, src[mid], src[mid - 1u])) == 2u) return SV_EMPTY;
            while (less && i < mid && j < right) {
                uint32_t take = ln_sort_less(vm, top, next, f, src[j], src[i]);
                if (take == 2u) return SV_EMPTY;
                dst[k++] = take ? src[j++] : src[i++];
            }
            while (i < mid) dst[k++] = src[i++];
            while (j < right) dst[k++] = src[j++];
        }
        uint16_t *swap = src; src = dst; dst = swap;
    }
    arr = top[0].v; h = LH(arr); st = LF(arr + OFF_ARR_STORAGE);
    int plain = (h & mask) == (CELL_ARRAY | (1u << 16)) && LF(arr + OFF_ARR_PROPS) == 0 && st != 0 && h >> 32 >= n && LF(st + OFF_SVA_LEN) >= n;
    for (uint32_t i = 0; i < n; i++) {
        uint32_t v = top[2u + src[i]].v;
        if (plain) { LF(st + OFF_SVA_SLOTS + i * 4u) = v; ln_wb(vm, st, LH(st), v); }
        else if (ln_pbv(next, top[0].v, SMI(i), v) == SV_EMPTY) return SV_EMPTY;
    }
    return top[0].v;
}
/* SV_EMPTY means that nothing has happened. */
LN_IN uint32_t ln_find(VmState *vm, LRoot *top, uint32_t bid, uint32_t o, uint32_t key) {
    uint8_t *cage = LN_CAGE;
    ENTER();
    uint64_t k = UNP(key), r;
    return ibex_try_coll_lookup_fast(vm, cage, UNP(o), &k, (bid << 16) | 1u, &r) ? ln_pack(vm, r) : SV_EMPTY;
}
LN_IN double ln_pow(double x, double y) {
    if (y == 2.0) return x * x;
    if (y != y || (fabs(x) == 1.0 && isinf(y))) return NAN;
    return pow(x, y);
}
/* Natives called through a function value. */
LN_NI uint32_t ln_native(LRoot *top, uint32_t cv, uint32_t tv, const uint32_t *args, uint32_t argc) {
    LN_VM;
    uint32_t bid = (uint32_t)(LH(cv) >> 32);
    switch (bid) {
    case BID_BOUND_CALLBACK: {
        uint32_t id = LF(cv + OFF_NF_BOUND_CAP), self, t, a[LN_MAX_ARGS];
        const BoundFnFast *b = id < vm->num_bound_fn_fast ? &vm->bound_fn_fast[id] : NULL;
        if (b == NULL || b->tag == 0 || b->tag > 3u || argc + b->tag > LN_MAX_ARGS) break;
        if (!pack_sv_noalloc(b->this_arg, &self) || !pack_sv_noalloc(b->target, &t)
            || (b->tag > 1u && !pack_sv_noalloc(b->arg0, &a[0])) || (b->tag > 2u && !pack_sv_noalloc(b->arg1, &a[1]))) break;
        if (TAG(t) != 0 || (uint8_t)LH(t) != CELL_CLOSURE) break;
        for (uint32_t i = 0; i < argc; i++) a[b->tag - 1u + i] = args[i];
        return ln_calln(top, t, self, a, b->tag - 1u + argc);
    }
    case BID_FUNCTION_CALL:
        /* The interpreter does not charge the call of the target here. */
        if (ln_is_native(cage, tv, BID_BOUND_CALLBACK) || ln_kind(cage, tv, CELL_PROXY)) break;
        return ln_calln(top, tv, argc ? args[0] : SV_UNDEFINED, args + (argc != 0), argc ? argc - 1u : 0u);
    case BID_FUNCTION_APPLY: {
        uint32_t r;
        if (argc >= 2u && ln_spread(vm, top, tv, args[0], args[1], &r)) return r;
        break;
    }
    case BID_ARRAY_CTOR: {
        uint32_t n = argc == 1u ? args[0] >> 3 : UINT32_MAX, p;
        if (n > 64u || TAG(args[0]) != STAG_SMI || (p = ln_bump(vm, LN_ARRAY_SIZE(LN_ARRAY_CAP(n)))) == 0) break;
        uint32_t arr = ln_make_array(vm, p, NULL, 0, LN_ARRAY_CAP(n));
        LH(arr) = CELL_ARRAY | (2u << 16) | ((uint64_t)n << 32);
        return arr;
    }
    case BID_DATAVIEW_GET_INT8 ... BID_DATAVIEW_GET_FLOAT64: case BID_DATAVIEW_SET_INT8 ... BID_DATAVIEW_SET_FLOAT64: {
        uint64_t w[3] = { UNP(ln_arg(args, argc, 0)), UNP(ln_arg(args, argc, 1)), UNP(ln_arg(args, argc, 2)) }, r;
        if (!ibex_try_call_dataview_fast(vm, cage, bid, UNP(tv), w, argc, &r)) break;
        return r < FIRST_TAG_BITS ? ln_num(vm, top, u64_to_f64(r)) : ln_pack(vm, r);
    }
    case BID_ARRAY_POP: {
        uint32_t v = ln_kind(cage, tv, CELL_ARRAY) ? lq_pop(tv) : SV_EMPTY;
        if (v != SV_EMPTY) return v;
        break;
    }
    case BID_MATH_MIN: case BID_MATH_MAX: case BID_MATH_POW: {
        double x, y;
        if (argc < 2u || !ln_f64(cage, args[0], &x)) break;
        for (uint32_t i = 1; i < argc; i++) {
            if (!ln_f64(cage, args[i], &y)) return ln_native_wide(top, cv, tv, args, argc);
            x = bid == BID_MATH_POW ? (i == 1u ? ln_pow(x, y) : x) : bid == BID_MATH_MIN ? ibex_js_min(x, y) : ibex_js_max(x, y);
        }
        return ln_num(vm, top, x);
    }
    case BID_ARRAY_SORT: {
        uint32_t v = argc == 1u ? ln_sort(top, tv, args[0]) : SV_EMPTY;
        if (v != SV_EMPTY || vm->status != DISPATCH_OK) return v;
        break;
    }
    case BID_ARRAY_PUSH:
        if (argc == 0 || TAG(tv) != 0 || (uint8_t)LH(tv) != CELL_ARRAY || !ln_clean(vm, tv) || LF(tv + OFF_ARR_PROPS) != 0) break;
        for (uint32_t i = 0; i < argc; i++) {
            ln_announce(vm, tv, args[i]);
            /* The runtime pushes the rest. */
            if (ln_extend(vm, tv, args[i]) == SV_EMPTY) return ln_native_wide(top, cv, tv, args + i, argc - i);
        }
        return ln_len(cage, tv);
    case BID_MAP_GET: case BID_MAP_HAS: case BID_SET_HAS: {
        uint32_t v = argc != 0 ? ln_find(vm, top, bid, tv, args[0]) : SV_EMPTY;
        if (v != SV_EMPTY) return v;
        break;
    }
    case BID_OBJECT_KEYS: {
        uint32_t v = argc != 0 && TAG(args[0]) == 0 && (uint8_t)LH(args[0]) == CELL_OBJECT ? ln_keys(vm, args[0]) : SV_EMPTY;
        if (v != SV_EMPTY) return v;
        break;
    }
    case BID_ARRAY_MAP: case BID_ARRAY_FILTER: case BID_ARRAY_REDUCE: case BID_ARRAY_FOR_EACH: case BID_ARRAY_SOME: case BID_ARRAY_EVERY: case BID_ARRAY_FIND: {
        uint32_t v = argc != 0 ? ln_each(top, bid, tv, args, argc) : SV_EMPTY;
        if (v != SV_EMPTY || vm->status != DISPATCH_OK) return v;
        break;
    }
    case BID_MAP_FOR_EACH: case BID_SET_FOR_EACH: {
        uint32_t v = argc != 0 ? ln_each_entry(top, bid == BID_MAP_FOR_EACH, tv, args[0], ln_arg(args, argc, 1)) : SV_EMPTY;
        if (v != SV_EMPTY || vm->status != DISPATCH_OK) return v;
        break;
    }
    default: break;
    }
    return ln_native_wide(top, cv, tv, args, argc);
}
LN_NI uint32_t ln_native_wide(LRoot *top, uint32_t cv, uint32_t tv, const uint32_t *args, uint32_t argc) {
    LN_VM;
    uint32_t bid = (uint32_t)(LH(cv) >> 32);
    if (argc <= 3u && bid != BID_INVOKE_HOST_CAP && bid != BID_INVOKE_EXTERNAL_NATIVE && bid != BID_FUNCTION_APPLY && bid != BID_REFLECT_APPLY) {
        ENTER();
        uint64_t w[4], r;
        for (uint32_t i = 0; i < argc; i++) w[i] = UNP(args[i]);
        if (ibex_try_call_native_fast(vm, cage, bid, UNP(tv), w, argc, &r)) { vm->record_box_floor = 0; return ln_pack(vm, r); }
    }
    return ln_call_slow(top, cv, tv, args, argc);
}
LN_IN uint32_t ln_invoke_with(VmState *vm, LRoot *top, const LEntry *f, uint32_t cv, uint32_t tv, const uint32_t *args, uint32_t argc, uint32_t rest) {
    uint32_t at = f->params - 1u, a[4];
    for (uint32_t i = 0; i < 4u; i++) a[i] = i == at ? rest : i < at ? ln_arg(args, argc, i) : SV_UNDEFINED;
    for (uint32_t i = 4u; i <= at; i++) top[i - 4u].v = i == at ? rest : ln_arg(args, argc, i);
    return f->fn(top, cv, tv, a[0], a[1], a[2], a[3]);
}
/* Pass the arguments from the last parameter on as one array, or below the slots of the callee when it only reads them. */
LN_NI uint32_t ln_invoke_rest(LRoot *top, const LEntry *f, uint32_t cv, uint32_t tv, const uint32_t *args, uint32_t argc) {
    LN_VM;
    uint32_t start = f->rest - 1u, n = argc > start ? argc - start : 0, cap = LN_ARRAY_CAP(n);
    if (f->flat & 1u) {
        for (uint32_t i = 0; i < n; i++) top[i].v = args[start + i];
        return ln_invoke_with(vm, top + n, f, cv, tv, args, argc, SMI(n));
    }
    uint32_t p = ln_bump(vm, LN_ARRAY_SIZE(cap)), arr, copy[LN_MAX_ARGS];
    if (LIKELY(p != 0)) arr = ln_make_array(vm, p, args + start, n, cap);
    else {
        LRoot *list = &top[2u + argc];
        top[0].v = cv; top[1].v = tv;
        for (uint32_t i = 0; i < argc; i++) top[2u + i].v = args[i];
        vm->lean_sp = &list->v;
        list->v = (uint32_t)ibex_slow_new_array(vm, cap);
        if (vm->status != DISPATCH_OK) return SV_EMPTY;
        for (uint32_t i = start; i < argc; i++) if (ln_push(list + 1, list->v, top[2u + i].v) == SV_EMPTY) return SV_EMPTY;
        cv = top[0].v; tv = top[1].v; arr = list->v;
        for (uint32_t i = 0; i < argc; i++) copy[i] = top[2u + i].v;
        args = copy;
    }
    return ln_invoke_with(vm, top, f, cv, tv, args, argc, arr);
}
/* Any other key than an index of an argument needs the array. The arguments end where the slots `S` of the function start. */
LN_COLD_NI uint32_t ln_arg_slow(LRoot *top, const LRoot *S, uint32_t n, uint32_t k) {
    LN_VM;
    top[0].v = k;
    uint32_t arr = ln_new_array(top + 1, (n + 3u) & ~3u);
    for (uint32_t i = 0; i < n && arr != SV_EMPTY; i++) {
        top[1].v = arr;
        arr = ln_push(top + 2, arr, (S - n + i)->v) == SV_EMPTY ? SV_EMPTY : top[1].v;
    }
    return arr == SV_EMPTY ? arr : ln_gbv(top + 1, arr, top[0].v);
}
LN_IN uint32_t ln_invoke(VmState *vm, LRoot *top, const LEntry *f, uint32_t cv, uint32_t tv, const uint32_t *args, uint32_t argc) {
    uint32_t a[4];
    if (UNLIKELY(f->rest)) return ln_invoke_rest(top, f, cv, tv, args, argc);
    for (uint32_t i = 0; i < 4u; i++) a[i] = ln_arg(args, argc, i);
    for (uint32_t i = 4u; i < f->params; i++) top[i - 4u].v = ln_arg(args, argc, i);
    return f->fn(top, cv, tv, a[0], a[1], a[2], a[3]);
}

/* Call a proxy whose handler has a compiled trap for that, in the slot where the runtime has found it for such handlers. */
LN_NI uint32_t ln_call_proxy(LRoot *top, uint32_t cv, uint32_t tv, const uint32_t *args, uint32_t argc) {
    LN_VM;
    uint32_t target = LF(cv + 8u), handler = LF(cv + 12u), cap = LN_ARRAY_CAP(argc), p;
    uint64_t trap;
    const ByValEntry *e;
    LFn f;
    /* It can be called, and nobody has revoked it. */
    if ((uint32_t)LH(cv) >> 16 == 0 || LH(cv) >> 32 != 0 || target == 0 || handler == 0 || (uint8_t)LH(handler) != CELL_OBJECT
        || (e = inline_by_val_get_raw_4way(vm->by_val_get, (uint32_t)(LH(handler) >> 32), 0xfffffffbu)) == NULL
        || !inline_read_own_slot(cage, cage + handler, (uint32_t)LH(handler) >> 16, e->slot_kind, &trap) || (trap & PTAG_MASK) != PTAG_OBJECT
        || (f = ln_quickly(vm, (uint32_t)trap)) == NULL || (p = ln_bump(vm, LN_ARRAY_SIZE(cap))) == 0) return ln_call_slow(top, cv, tv, args, argc);
    return f(top, (uint32_t)trap, handler, target, tv, ln_make_array(vm, p, args, argc, cap), SV_UNDEFINED);
}
LN_NI uint32_t ln_calln_slow(LRoot *top, uint32_t cv, uint32_t tv, const uint32_t *args, uint32_t argc) {
    LN_VM;
    if (LIKELY(TAG(cv) == 0)) {
        uint64_t h = LH(cv);
        if (LIKELY((uint8_t)h == CELL_CLOSURE) && LIKELY(LF(cv + OFF_CL_MOD_ID) == vm->cur_module_id)) {
            const LEntry *f = &ln_tab[h >> 32];
            if (LIKELY(f->fn != NULL && !(f->flags & FUNC_FLAG_CLASS_CTOR))) return ln_invoke(vm, top, f, cv, tv, args, argc);
        }
        if ((uint8_t)h == CELL_NATIVE_FN) {
            uint32_t v = ln_simple(vm, (uint32_t)(h >> 32), tv, ln_arg(args, argc, 0), ln_arg(args, argc, 1), argc);
            return v != SV_EMPTY ? v : ln_native(top, cv, tv, args, argc);
        }
        if ((uint8_t)h == CELL_PROXY) return ln_call_proxy(top, cv, tv, args, argc);
    }
    return ln_call_slow(top, cv, tv, args, argc);
}
LN_NI uint32_t ln_calln(LRoot *top, uint32_t cv, uint32_t tv, const uint32_t *args, uint32_t argc) {
    LN_VM;
    LFn f = ln_quickly(vm, cv);
    if (UNLIKELY(f == NULL)) return ln_calln_slow(top, cv, tv, args, argc);
    return f(top, cv, tv, ln_arg(args, argc, 0), ln_arg(args, argc, 1), ln_arg(args, argc, 2), ln_arg(args, argc, 3));
}
/* Call with at most three arguments. */
LN_NI uint32_t ln_call_any(LRoot *top, uint32_t cv, uint32_t tv, uint32_t a0, uint32_t a1, uint32_t a2, uint32_t argc) {
    LN_VM;
    if (TAG(cv) == 0 && (uint8_t)LH(cv) == CELL_NATIVE_FN) {
        uint32_t v = ln_simple(vm, (uint32_t)(LH(cv) >> 32), tv, a0, a1, argc);
        if (v != SV_EMPTY) return v;
    }
    top[0].v = a0; top[1].v = a1; top[2].v = a2;
    return ln_calln_slow(top + argc, cv, tv, &top->v, argc);
}
/* Builtins that are common as values, one function each. */
#define LN_BUILTIN(name) LN_NI uint32_t name(LRoot *top, uint32_t cv, uint32_t tv, uint32_t a0, uint32_t a1, uint32_t a2, uint32_t argc)
#define LN_SIMPLE(name, bid) LN_BUILTIN(name) { \
    LN_VM; \
    uint32_t v = ln_simple(vm, bid, tv, a0, a1, argc); \
    return LIKELY(v != SV_EMPTY) ? v : ln_call_any(top, cv, tv, a0, a1, a2, argc); }
LN_SIMPLE(ln_is_same, BID_OBJECT_IS)
LN_SIMPLE(ln_has_own, BID_OBJECT_PROTO_HAS_OWN)
LN_SIMPLE(ln_tests_array, BID_ARRAY_IS_ARRAY)
LN_SIMPLE(ln_clz32, BID_MATH_CLZ32)
LN_SIMPLE(ln_push_one, BID_ARRAY_PUSH)
/* A value that needs no box, first an object or a string. */
LN_IN int ln_narrow(uint64_t w, uint32_t *v) {
    if (LIKELY((w & PTAG_MASK) == PTAG_OBJECT)) { *v = (uint32_t)w; return 1; }
    if (LIKELY((w & PTAG_MASK) == PTAG_STRING)) { *v = (uint32_t)w | STAG_STRING; return 1; }
    return pack_sv_noalloc(w, v);
}
LN_BUILTIN(ln_bound) {
    LN_VM;
    uint32_t id = LF(cv + OFF_NF_BOUND_CAP), self, t, x, y;
    const BoundFnFast *b = &vm->bound_fn_fast[id];
    LFn f;
    if (UNLIKELY(id >= vm->num_bound_fn_fast) || UNLIKELY(b->tag - 1u > 2u) || UNLIKELY(argc > 2u) || UNLIKELY(!ln_narrow(b->this_arg, &self)) || UNLIKELY(!ln_narrow(b->target, &t))
        || UNLIKELY((f = ln_quickly(vm, t)) == NULL)) return ln_call_any(top, cv, tv, a0, a1, a2, argc);
    if (b->tag == 1u) return f(top, t, self, a0, a1, SV_UNDEFINED, SV_UNDEFINED);
    if (UNLIKELY(!ln_narrow(b->arg0, &x))) return ln_call_any(top, cv, tv, a0, a1, a2, argc);
    if (LIKELY(b->tag == 2u)) return f(top, t, self, x, a0, a1, SV_UNDEFINED);
    if (UNLIKELY(!ln_narrow(b->arg1, &y))) return ln_call_any(top, cv, tv, a0, a1, a2, argc);
    return f(top, t, self, x, y, a0, a1);
}
/* The value that `w` stands for in a call of the closure `cl`. A variable is in the slot at `off` of `from`. */
LN_IN uint32_t ln_source(const uint8_t *cage, LSource w, uint32_t cl, uint32_t self, uint32_t arg, uint32_t *from, uint32_t *off) {
    if (w.what == LN_THIS) return self;
    if (w.what == LN_ARGUMENT) return w.upval == 0 ? arg : SV_UNDEFINED;
    *from = cl; *off = OFF_CL_UPVALS + w.upval * 4u;
    uint32_t v = LF(cl + *off);
    if (w.what == LN_CAPTURED) return v;
    if (TAG(v) == STAG_CELL) { *from = v - STAG_CELL; *off = 8u; }
    else if (ln_kind(cage, v, CELL_ARRAY)) { *from = LF(v + OFF_ARR_STORAGE); *off = OFF_SVA_SLOTS + w.at * 4u; }
    else return SV_EMPTY;
    return LF(*from + *off);
}
LN_NI void ln_away_learn(uint32_t o, uint32_t atom, uint32_t get) {
    LN_VM;
    LAway *w = LN_AWAY(o, atom);
    uint32_t cl = get, self = o, arg = SV_UNDEFINED, from = 0, off = 0, at, n = 0, bound = ln_is_native(cage, get, BID_BOUND_CALLBACK);
    if (bound) {
        uint32_t id = LF(get + OFF_NF_BOUND_CAP);
        const BoundFnFast *b = &vm->bound_fn_fast[id];
        if (id >= vm->num_bound_fn_fast || b->tag - 1u > 2u || !ln_narrow(b->this_arg, &self) || !ln_narrow(b->target, &cl) || (b->tag > 1u && !ln_narrow(b->arg0, &arg))) return;
    }
    if (!ln_kind(cage, cl, CELL_CLOSURE) || LF(cl + OFF_CL_MOD_ID) != vm->cur_module_id) return;
    const LPass *p = &ln_passes[ln_tab[LH(cl) >> 32].flat >> 1];
    if (p->of.what == 0 || bound != (p->of.what == LN_THIS && p->key.what == LN_ARGUMENT)) return;
    uint32_t v = ln_source(cage, p->of, cl, self, arg, &from, &off);
    if (p->key.what != 0) {
        uint32_t k = ln_source(cage, p->key, cl, self, arg, &at, &at);
        const uint8_t *name;
        if (!ln_kind(cage, v, CELL_OBJECT) || TAG(k) != STAG_STRING || !ln_text(vm, k, &name, &n)) return;
        while (n != 0) if (name[--n] >= 128u) return;
        const LWide *e = ln_third(vm->by_val_get, LH(v), k);
        if (e == NULL || (uint32_t)e[1].v >> 24 != PIC_OWN_INLINE || ibex_aot_ambiguous_shape(vm, (uint32_t)(LH(v) >> 32))) return;
        from = v; off = ln_offset((uint32_t)e[1].v & 0xffffffu, (uint32_t)LH(v) >> 16);
    }
    if (from == 0 || ln_young(vm, o) || ln_young(vm, get) || ln_young(vm, cl) || ln_young(vm, from)) return;
    w->g.key = LH(o) & LMASK; w->key = (uint8_t)LH(from) == CELL_OBJECT ? (LH(from) & LMASK) : 0; w->self = o; w->atom = atom; w->from = from; w->off = off; w->units = bound || p->of.what == LN_VARIABLE;
    ln_hold(&w->g);
}
/* Every other builtin: nothing here knows more about it than the runtime. */
LN_BUILTIN(ln_direct) {
    LN_VM;
    uint64_t w[4], r;
    if (argc != 0) w[0] = aot_unpack_field(cage, a0);
    if (argc > 1u) w[1] = aot_unpack_field(cage, a1);
    if (argc > 2u) w[2] = aot_unpack_field(cage, a2);
    ENTER();
    if (LIKELY(ibex_try_call_native_fast(vm, cage, (uint32_t)(LH(cv) >> 32), aot_unpack_field(cage, tv), w, argc, &r))) { vm->record_box_floor = 0; return ln_pack(vm, r); }
    top[0].v = a0; top[1].v = a1; top[2].v = a2;
    return ln_call_slow(top + argc, cv, tv, &top->v, argc);
}
LN_BUILTIN(ln_reflect_apply) {
    LN_VM;
    uint32_t r;
    return argc == 3u && ln_spread(vm, top, a0, a1, a2, &r) ? r : ln_call_any(top, cv, tv, a0, a1, a2, argc);
}
/* `super.name` calls this too. */
LN_BUILTIN(ln_reflect_get) {
    uint32_t v = argc - 2u < 2u && TAG(a1) == STAG_STRING ? lq_at(a0, a1) : SV_EMPTY;
    return LIKELY(v != SV_EMPTY) ? v : ln_direct(top, cv, tv, a0, a1, a2, argc);
}
/* @ref LLP 0024#20-direct-regular-expression-calls-2026-12-19 — no frame, no roots, and any doubt declines. */
LN_BUILTIN(ln_regexp) {
    LN_VM;
    uint64_t w[2] = { UNP(a0), UNP(a1) }, r;
    return LIKELY(ibex_aot_call_regexp(vm, cage, UNP(cv), UNP(tv), w, argc, 0, &r)) ? ln_pack(vm, r) : ln_direct(top, cv, tv, a0, a1, a2, argc);
}
/* A compiled function whose last parameter takes the rest of the arguments, like `ln_invoke_rest`. */
LN_BUILTIN(ln_call_rest) {
    LN_VM;
    const LEntry *f = &ln_tab[LH(cv) >> 32];
    uint32_t start = f->rest - 1u, at = f->params - 1u, n = argc > start ? argc - start : 0, list, p;
    if (UNLIKELY(f->fn == NULL) || UNLIKELY(f->flags & FUNC_FLAG_CLASS_CTOR) || UNLIKELY(at > 3u)) return ln_call_any(top, cv, tv, a0, a1, a2, argc);
    const uint32_t e[3] = { start == 0 ? a0 : start == 1u ? a1 : a2, start == 0 ? a1 : a2, a2 };
    if (f->flat & 1u) {
        for (uint32_t i = 0; i < 3u; i++) top[i].v = e[i];
        top += n; list = SMI(n);
    } else {
        if (UNLIKELY((p = ln_bump(vm, LN_ARRAY_SIZE(4u))) == 0)) return ln_call_any(top, cv, tv, a0, a1, a2, argc);
        list = ln_make_array(vm, p, NULL, 0, 4u);
        for (uint32_t i = 0; i < 3u; i++) LF(p + OFF_SVA_SLOTS + i * 4u) = i < n ? e[i] : SV_EMPTY;
        LF(p + OFF_SVA_LEN) = n;
        LH(list) = CELL_ARRAY | (1u << 16) | ((uint64_t)n << 32);
    }
    return f->fn(top, cv, tv, at == 0 ? list : a0, at == 1u ? list : a1, at == 2u ? list : a2, at == 3u ? list : SV_UNDEFINED);
}
typedef uint32_t (*LNative)(LRoot *top, uint32_t cv, uint32_t tv, uint32_t a0, uint32_t a1, uint32_t a2, uint32_t argc);
/* `ln_native` knows the ones behind `ln_call_any`, or `ln_simple` does. All others are for `ln_direct`. */
static const LNative ln_natives[512] = {
    [BID_OBJECT_IS] = ln_is_same, [BID_OBJECT_PROTO_HAS_OWN] = ln_has_own, [BID_ARRAY_IS_ARRAY] = ln_tests_array, [BID_MATH_CLZ32] = ln_clz32,
    [BID_ARRAY_PUSH] = ln_push_one, [BID_BOUND_CALLBACK] = ln_bound, [BID_REGEXP_TEST] = ln_regexp, [BID_REGEXP_EXEC] = ln_regexp, [BID_STRING_REPLACE] = ln_regexp,
    [BID_FUNCTION_CALL] = ln_call_any, [BID_FUNCTION_APPLY] = ln_call_any, [BID_STRING_CHAR_CODE_AT] = ln_call_any, [BID_MATH_IMUL] = ln_call_any,
    [BID_MATH_FLOOR] = ln_call_any, [BID_MATH_CEIL] = ln_call_any, [BID_MATH_ROUND] = ln_call_any, [BID_MATH_TRUNC] = ln_call_any,
    [BID_MATH_MAX] = ln_call_any, [BID_MATH_MIN] = ln_call_any, [BID_MATH_POW] = ln_call_any, [BID_ARRAY_CTOR] = ln_call_any,
    [BID_DATAVIEW_GET_INT8 ... BID_DATAVIEW_GET_FLOAT64] = ln_call_any, [BID_DATAVIEW_SET_INT8 ... BID_DATAVIEW_SET_FLOAT64] = ln_call_any,
    [BID_ARRAY_POP] = ln_call_any, [BID_ARRAY_SORT] = ln_call_any, [BID_MAP_GET] = ln_call_any, [BID_MAP_HAS] = ln_call_any, [BID_SET_HAS] = ln_call_any,
    [BID_OBJECT_KEYS] = ln_call_any, [BID_OBJECT_HAS_OWN] = ln_call_any, [BID_ARRAY_MAP] = ln_call_any, [BID_ARRAY_FILTER] = ln_call_any, [BID_ARRAY_REDUCE] = ln_call_any,
    [BID_ARRAY_FOR_EACH] = ln_call_any, [BID_ARRAY_SOME] = ln_call_any, [BID_ARRAY_EVERY] = ln_call_any, [BID_ARRAY_FIND] = ln_call_any,
    [BID_INVOKE_HOST_CAP] = ln_call_any, [BID_INVOKE_EXTERNAL_NATIVE] = ln_call_any, [BID_REFLECT_APPLY] = ln_reflect_apply, [BID_REFLECT_GET] = ln_reflect_get,
    [BID_MAP_FOR_EACH] = ln_call_any, [BID_SET_FOR_EACH] = ln_call_any,
};
LN_IN LNative ln_native_of(uint32_t bid) { return bid >= 512u ? ln_call_any : ln_natives[bid] != NULL ? ln_natives[bid] : ln_direct; }
LN_NI uint32_t ln_call(LRoot *top, uint32_t cv, uint32_t tv, uint32_t a0, uint32_t a1, uint32_t a2, uint32_t argc) {
    LN_VM;
    if (LIKELY(TAG(cv) == 0)) {
        uint64_t h = LH(cv);
        if (LIKELY((uint8_t)h == CELL_CLOSURE)) {
            LFn f = ln_quick[h >> 32];
            if (LIKELY(LF(cv + OFF_CL_MOD_ID) == vm->cur_module_id)) {
                if (LIKELY(f != NULL)) return f(top, cv, tv, a0, a1, a2, SV_UNDEFINED);
                if (ln_tab[h >> 32].rest) return ln_call_rest(top, cv, tv, a0, a1, a2, argc);
            }
        } else if ((uint8_t)h == CELL_NATIVE_FN) return ln_native_of((uint32_t)(h >> 32))(top, cv, tv, a0, a1, a2, argc);
    }
    return ln_call_any(top, cv, tv, a0, a1, a2, argc);
}
/* The callee can hold nothing but this function or `undefined`. */
LN_IN int ln_sure(VmState *vm, const uint8_t *cage, uint32_t cv, uint32_t fn) {
    if (LN_STRESS && cv != SV_UNDEFINED && !ln_is(vm, cage, cv, fn)) __builtin_trap();
    return LIKELY(cv != SV_UNDEFINED);
}
LN_COLD uint32_t ln_not_fn(LRoot *top) { return ln_call_any(top, SV_UNDEFINED, SV_UNDEFINED, SV_UNDEFINED, SV_UNDEFINED, SV_UNDEFINED, 0); }
LN_COLD_NI uint32_t ln_callprop_slow(LRoot *top, uint32_t o, uint32_t a0, uint32_t a1, LSite *c, uint32_t argc) {
    LRoot *args = top;
    args[0].v = a0; args[1].v = a1;
    top += argc;
    LN_VM;
    uint32_t callee = ln_away(vm, o, c, 1);
    if (LIKELY(callee != SV_EMPTY)) return ln_calln(top, callee, o, &args->v, argc);
    uint64_t key = ln_key(vm, o), tag = ln_tag(key, c->atom), ov = UNP(o), cv;
    const LRare *r = ln_rarely(tag);
    if (r->tag == tag && r->kind == PIC_OWN_GETTER) ln_away_learn(o, c->atom, ln_pair(cage, o, r, 16u));
    ENTER();
    Pic4 *pic = ln_pic(vm, c);
    if (!ibex_aot_get_callee(vm, cage, ov, (uint16_t)c->atom, pic, &cv)) {
        cv = ibex_slow_get_prop_for_call(vm, &ov, c->atom, pic);
        if (UNLIKELY(vm->status != DISPATCH_OK)) return SV_EMPTY;
    }
    ln_share(c->atom, key, pic);
    uint32_t self = SV_EMPTY;
    if (!pack_sv_noalloc(cv, &callee)) callee = SV_UNDEFINED;
    /* The receiver of a numeric method can need a box: root the callee meanwhile. */
    if (!pack_sv_noalloc(ov, &self)) {
        top[0].v = callee; vm->lean_sp = &top[1].v;
        self = ln_pack(vm, ov); callee = top[0].v;
        if (self == SV_EMPTY) return SV_EMPTY;
    }
    return ln_calln(top, callee, self, &args->v, argc);
}
/* A method call: the callee that the site has found for receivers with one key, or for the receiver `self`. The
 * last argument of `code` is `last`: the number of arguments for a builtin, and nothing for a compiled function.
 * `form` to `end` are the builtins of this name in `ln_forms`. */
typedef struct { LGuard g; LFn code; uint32_t cv, last, self; uint16_t form, end; LSite site; } LMeth;
LN_IN int ln_meets(const uint8_t *cage, uint32_t o, const LMeth *m) { return LIKELY(TAG(o) == 0) && LIKELY((LH(o) & LMASK) == m->g.key); }
/* A method in a slot of the receiver itself, at the offset `at`. */
LN_NI uint32_t ln_call_own(LRoot *top, uint32_t at, uint32_t o, uint32_t a0, uint32_t a1, uint32_t a2, uint32_t argc) {
    LN_VM;
    return ln_call(top, LF(o + at), o, a0, a1, a2, argc);
}
LN_IN void ln_meet(VmState *vm, LMeth *m, uint32_t o, uint64_t key, uint32_t cv, uint32_t argc) {
    const uint8_t *cage = LN_CAGE;
    uint64_t tag = ln_tag(key, m->site.atom);
    const LProp *p = ln_prop(tag);
    const LRare *r = ln_rarely(tag);
    uint32_t self = 0, props = 0;
    LFn code = ln_call;
    if (!ln_learns(&m->g, &m->site.vote, key)) return;
    if (p->tag == tag) ln_teach(&m->site, key, p);
    else if (r->tag == tag && r->kind == LN_FUNCTION_PROP) props = LF(o + OFF_NF_PROPS);
    else return;
    if (p->tag != tag || p->off != 0) {
        /* What a frozen object holds never changes, but other objects with its shape hold other values. */
        if (!ln_young(vm, o) && (LH(o) & FLAG_FROZEN) && (props == 0 || (LH(props) & FLAG_FROZEN))) { self = o; key = LN_SELF; }
        else if (props != 0 || (p->off & LN_FAR)) return;
        else { code = ln_call_own; cv = p->off; }
    }
    if (code == ln_call) {
        if (TAG(cv) != 0 || ln_young(vm, cv)) return;
        LFn f = ln_quickly(vm, cv);
        uint64_t h = LH(cv);
        if (f != NULL) { code = f; argc = SV_UNDEFINED; }
        else if ((uint8_t)h == CELL_NATIVE_FN) code = ln_native_of((uint32_t)(h >> 32));
        else if ((uint8_t)h == CELL_CLOSURE && LF(cv + OFF_CL_MOD_ID) == vm->cur_module_id && ln_tab[h >> 32].rest) code = ln_call_rest;
        ln_hold(&m->g);
    }
    m->g.key = key; m->code = code; m->cv = cv; m->last = argc; m->self = self;
}
LN_NI uint32_t ln_callprop_far(LRoot *top, uint32_t o, uint32_t a0, uint32_t a1, LMeth *m, uint32_t argc) {
    LN_VM;
    uint64_t key = ln_key(vm, o);
    uint32_t cv = m->cv;
    /* The header of most builtin receivers does not tell their key. */
    int known = (key == m->g.key && key != LN_NO_KEY) || (m->g.key == LN_SELF && o == m->self);
    if (!known) {
        cv = ln_read(vm, o, ln_tag(key, m->site.atom));
        if (UNLIKELY(cv == SV_EMPTY)) return ln_callprop_slow(top, o, a0, a1, &m->site, argc);
        ln_meet(vm, m, o, key, cv, argc);
    }
    if (m->form != m->end && cv != ln_fn[m->form] && cv != ln_fn[m->end - 1u] && ln_kind(cage, cv, CELL_NATIVE_FN)) ln_admit(m->form, m->end, o, cv, m->site.atom);
    return known ? m->code(top, m->cv, o, a0, a1, SV_UNDEFINED, m->last) : ln_call(top, cv, o, a0, a1, SV_UNDEFINED, argc);
}
/* First a compiled method of a plain object, at a site that meets many shapes. */
LN_NI uint32_t ln_callprop(LRoot *top, uint32_t o, uint32_t a0, uint32_t a1, LMeth *m, uint32_t argc) {
    LN_VM;
    if (LIKELY(ln_kind(cage, o, CELL_OBJECT))) {
        uint64_t tag = ln_tag(LH(o), m->site.atom);
        const LProp *p = ln_prop(tag);
        if (LIKELY(p->tag == tag) && LIKELY(m->g.left != 0)) {
            uint32_t cv = ln_known(cage, o, p);
            LFn f = ln_quickly(vm, cv);
            if (LIKELY(f != NULL)) { m->g.left--; return f(top, cv, o, a0, a1, SV_UNDEFINED, SV_UNDEFINED); }
        }
    }
    return ln_callprop_far(top, o, a0, a1, m, argc);
}
LN_IN uint32_t ln_callprop_any(VmState *vm, LRoot *top, uint32_t o, uint32_t a0, uint32_t a1, LMeth *m, uint32_t argc) {
    return ln_meets(LN_CAGE, o, m) ? m->code(top, m->cv, o, a0, a1, SV_UNDEFINED, m->last) : ln_callprop(top, o, a0, a1, m, argc);
}
/* `f.call(a0, a1)` goes straight to a compiled function. */
LN_NI uint32_t ln_method_call(LRoot *top, uint32_t o, uint32_t a0, uint32_t a1, LMeth *m, uint32_t argc) {
    LN_VM;
    LFn f = ln_through(vm, o, LQ_call);
    return LIKELY(f != NULL) ? f(top, o, a0, a1, SV_UNDEFINED, SV_UNDEFINED, SV_UNDEFINED) : ln_callprop_any(vm, top, o, a0, a1, m, argc);
}
/* So does `f.apply(a0, list)` with four elements at most. */
LN_IN int ln_unpack(const VmState *vm, uint32_t list, uint32_t *e) {
    const uint8_t *cage = LN_CAGE;
    if (!ln_kind(cage, list, CELL_ARRAY)) return 0;
    uint64_t h = LH(list);
    uint32_t n = (uint32_t)(h >> 32), st = LF(list + OFF_ARR_STORAGE);
    if ((uint32_t)h >> 16 != 1u || (h & FLAG_ARRAY_HAS_INDEX_PROPS) || n > 4u || LF(list + OFF_ARR_PROTO) != vm->array_proto || LF(list + OFF_ARR_PROPS) != 0 || st == 0 || n > LF(st + OFF_SVA_LEN)) return 0;
    for (uint32_t i = 0; i < 4u; i++) e[i] = i < n ? LF(st + OFF_SVA_SLOTS + i * 4u) : SV_UNDEFINED;
    return e[0] != SV_EMPTY && e[1] != SV_EMPTY && e[2] != SV_EMPTY && e[3] != SV_EMPTY;
}
LN_NI uint32_t ln_method_apply(LRoot *top, uint32_t o, uint32_t a0, uint32_t a1, LMeth *m, uint32_t argc) {
    LN_VM;
    LFn f = ln_through(vm, o, LQ_apply);
    uint32_t e[4], r;
    if (LIKELY(f != NULL) && LIKELY(ln_unpack(vm, a1, e))) return f(top, o, a0, e[0], e[1], e[2], e[3]);
    return f != NULL && ln_spread(vm, top, o, a0, a1, &r) ? r : ln_callprop_any(vm, top, o, a0, a1, m, argc);
}
/* The same when the site has already read the method `cv`. */
LN_NI uint32_t ln_apply(LRoot *top, uint32_t cv, uint32_t o, uint32_t a0, uint32_t a1) {
    LN_VM;
    LFn f = cv == ln_fn[LQ_apply] ? ln_through(vm, o, LQ_apply) : NULL;
    uint32_t e[4], r;
    if (LIKELY(f != NULL) && LIKELY(ln_unpack(vm, a1, e))) return f(top, o, a0, e[0], e[1], e[2], e[3]);
    return f != NULL && ln_spread(vm, top, o, a0, a1, &r) ? r : ln_call(top, cv, o, a0, a1, SV_UNDEFINED, 2);
}
/* The place in `ln_rare` for the prototype that goes with the first shape of the instances of a constructor. No object has
 * a key like this. */
#define LN_ROOT(shape) ((uint64_t)(shape) << 32 | 0xffffffffu)
LN_NI uint32_t ln_new(LRoot *top, uint32_t cv, const uint32_t *args, uint32_t argc) {
    LN_VM;
    if (LIKELY(TAG(cv) == 0) && LIKELY((uint8_t)LH(cv) == CELL_CLOSURE)) {
        uint32_t id = (uint32_t)(LH(cv) >> 32), shape = LF(cv + OFF_CL_INSTANCE_SHAPE), props = LF(cv + OFF_CL_PROPS);
        uint64_t inst;
        if (LIKELY(shape != 0 && props != 0 && LF(cv + OFF_CL_MOD_ID) == vm->cur_module_id)) {
            const LEntry *f = &ln_tab[id];
            if (LIKELY(f->fn != NULL && !(f->flags & FUNC_FLAG_NON_CONSTRUCTOR_MASK) && vm->funcs[id].code != NULL
                && inline_alloc_ctor_inst(vm, cage, shape, props, vm->funcs[id].ctor_inline_cap, &inst))) {
                top[0].v = (uint32_t)inst; top[1].v = cv;
                if (ln_rarely(LN_ROOT(shape))->tag != LN_ROOT(shape) && !ln_young(vm, LF((uint32_t)inst + OFF_OBJ_PROTO))) ln_rare_is(vm, LN_ROOT(shape), 0, LF((uint32_t)inst + OFF_OBJ_PROTO), 0);
                uint32_t r = ln_invoke(vm, top + 2, f, cv, (uint32_t)inst, args, argc);
                return r == SV_EMPTY || TAG(r) == 0 ? r : top[0].v;
            }
        }
    }
    ENTER();
    uint64_t wide[LN_MAX_ARGS], ret = ETAG_UNDEFINED;
    for (uint32_t i = 0; i < argc; i++) wide[i] = UNP(args[i]);
    CallFrame *fp = vm->fp;
    int32_t st = ibex_aot_compact_construct(vm, fp, UNP(cv), wide, (uint64_t)argc << 48, &ret);
    vm->fp = fp; vm->record_box_floor = 0;
    if (UNLIKELY(st != DISPATCH_OK)) { if (vm->status == DISPATCH_OK) vm->status = st; return SV_EMPTY; }
    return ln_pack(vm, ret);
}
/* The same with four arguments at most, once `ln_new` has met the constructor. */
LN_NI uint32_t ln_new_few(LRoot *top, uint32_t cv, uint32_t a0, uint32_t a1, uint32_t a2, uint32_t a3, uint32_t argc) {
    LN_VM;
    if (LIKELY(TAG(cv) == 0) && LIKELY((uint8_t)LH(cv) == CELL_CLOSURE) && LIKELY(LF(cv + OFF_CL_MOD_ID) == vm->cur_module_id)) {
        uint32_t id = (uint32_t)(LH(cv) >> 32), shape = LF(cv + OFF_CL_INSTANCE_SHAPE), cap = vm->funcs[id].ctor_inline_cap, p = vm->nursery_ptr;
        const LRare *r = ln_rarely(LN_ROOT(shape));
        const LEntry *f = &ln_tab[id];
        if (LIKELY(r->tag == LN_ROOT(shape)) && LIKELY(f->fn != NULL) && LIKELY(f->rest == 0) && LIKELY(f->params <= 4u) && LIKELY(!(f->flags & FUNC_FLAG_NON_CONSTRUCTOR_MASK))
            && LIKELY((cap & 1u) == 0) && LIKELY(cap - 2u <= 30u) && LIKELY(p + 160u <= vm->nursery_end) && !(LN_STRESS && vm->gc_stress)) {
            vm->nursery_ptr = p + 16u + cap * 4u;
            LH(p) = CELL_OBJECT | cap << 16 | (uint64_t)shape << 32;
            LW(p + 8u) = (uint64_t)r->base << 32;
            /* What this writes behind the object is free. */
            for (uint32_t i = 0; i < cap; i += 4u) {
                LW(p + OFF_OBJ_SLOTS + i * 4u) = SV_EMPTY | (uint64_t)SV_EMPTY << 32;
                LW(p + OFF_OBJ_SLOTS + 8u + i * 4u) = SV_EMPTY | (uint64_t)SV_EMPTY << 32;
                __asm__("" : : : "memory");
            }
            top[0].v = p; top[1].v = cv;
            uint32_t v = f->fn(top + 2, cv, p, a0, a1, a2, a3);
            return v == SV_EMPTY || TAG(v) == 0 ? v : top[0].v;
        }
    }
    top[0].v = a0; top[1].v = a1; top[2].v = a2; top[3].v = a3;
    return ln_new(top + argc, cv, &top->v, argc);
}
/* Cached instance layout for a direct constructor site. */
typedef struct { LGuard g; uint32_t proto, cap; } LCtor;
LN_LEAF_STORE uint32_t ln_alloc_ctor(uint32_t cv, const LCtor *c) {
    LN_VM;
    uint32_t shape = LF(cv + OFF_CL_INSTANCE_SHAPE), p = vm->nursery_ptr, cap = c->cap;
    if (UNLIKELY(shape != (uint32_t)c->g.key) || UNLIKELY(shape == 0) || UNLIKELY(p + 160u > vm->nursery_end) || (LN_STRESS && vm->gc_stress)) return SV_EMPTY;
    vm->nursery_ptr = p + 16u + cap * 4u;
    LH(p) = CELL_OBJECT | cap << 16 | (uint64_t)shape << 32;
    LW(p + 8u) = (uint64_t)c->proto << 32;
    typedef uint32_t __attribute__((vector_size(16))) v4u32;
    v4u32 emp = { SV_EMPTY, SV_EMPTY, SV_EMPTY, SV_EMPTY };
    uint8_t *dst = cage + p + OFF_OBJ_SLOTS;
    switch (cap >> 2) {
    case 8: memcpy(dst + 112, &emp, 16); /* fallthrough */
    case 7: memcpy(dst +  96, &emp, 16); /* fallthrough */
    case 6: memcpy(dst +  80, &emp, 16); /* fallthrough */
    case 5: memcpy(dst +  64, &emp, 16); /* fallthrough */
    case 4: memcpy(dst +  48, &emp, 16); /* fallthrough */
    case 3: memcpy(dst +  32, &emp, 16); /* fallthrough */
    case 2: memcpy(dst +  16, &emp, 16); /* fallthrough */
    case 1: memcpy(dst +   0, &emp, 16);
    }
    if (cap & 2u) LW(p + OFF_OBJ_SLOTS + (cap - 2u) * 4u) = SV_EMPTY | (uint64_t)SV_EMPTY << 32;
    return p;
}
LN_COLD_NI uint32_t ln_new_ctor(LRoot *top, uint32_t cv, LCtor *c, uint32_t a0, uint32_t a1, uint32_t a2, uint32_t a3, uint32_t argc) {
    LN_VM;
    top[0].v = cv;
    uint32_t v = ln_new_few(top + 1, cv, a0, a1, a2, a3, argc);
    cv = top[0].v;
    if (v != SV_EMPTY && TAG(cv) == 0 && (uint8_t)LH(cv) == CELL_CLOSURE && LF(cv + OFF_CL_MOD_ID) == vm->cur_module_id) {
        uint32_t id = (uint32_t)(LH(cv) >> 32), shape = LF(cv + OFF_CL_INSTANCE_SHAPE), cap = vm->funcs[id].ctor_inline_cap;
        const LRare *r = ln_rarely(LN_ROOT(shape));
        if (shape != 0 && r->tag == LN_ROOT(shape) && (cap & 1u) == 0 && cap - 2u <= 30u) {
            c->g.key = shape; c->proto = r->base; c->cap = cap; ln_hold(&c->g);
        }
    }
    return v;
}
/* A derived constructor has returned `v`, which is no object. This is an error of its caller. */
LN_NI uint32_t ln_no_instance(LRoot *top, uint32_t v) {
    LN_VM;
    ENTER();
    ibex_slow_derived_ctor_bad_ret(vm, UNP(v));
    return SV_EMPTY;
}
LN_COLD uint32_t ln_refill(LRoot *top);
extern uint64_t ibex_aot_super(VmState *vm, uint32_t bid, const uint64_t *args, uint32_t argc, uint64_t target);
/* `super(...)` for `new.target`. `args` are the parent, the new object, and the arguments or one array with them. */
LN_NI uint32_t ln_super(LRoot *top, uint32_t target, uint32_t bid, const uint32_t *args, uint32_t argc) {
    LN_VM;
    uint32_t cv = args[0], n = argc - 2u, e[4], known = bid == BID_CALL_SUPER;
    const uint32_t *list = args + 2;
    top[0].v = target;
    if (LIKELY((TAG(cv) | TAG(args[1])) == 0) && LIKELY((uint8_t)LH(cv) == CELL_CLOSURE) && LIKELY(LF(cv + OFF_CL_MOD_ID) == vm->cur_module_id) && LIKELY(!(vm->funcs[LH(cv) >> 32].flags & FUNC_FLAG_NON_CONSTRUCTOR_MASK))) {
        const LEntry *f = &ln_tab[LH(cv) >> 32];
        if (!known && ln_unpack(vm, args[2], e)) { list = e; n = (uint32_t)(LH(args[2]) >> 32); known = 1; }
        if (LIKELY(f->fn != NULL) && LIKELY(known)) {
            uint32_t r = ln_invoke(vm, top + 1, f, cv, args[1], list, n);
            return r == SV_EMPTY || TAG(r) == 0 ? r : args[1];
        }
        /* The interpreter charges for a parent unless its arguments are too many. */
        if ((known || (LH(args[2]) >> 32 <= LN_MAX_ARGS && (uint32_t)LH(args[2]) >> 16 < 2u)) && UNLIKELY(--vm->fuel_budget_left == 0) && ln_refill(top + 1) == SV_EMPTY) return SV_EMPTY;
    }
    top += 1;
    ENTER();
    uint64_t w[LN_MAX_ARGS], r;
    for (uint32_t i = 0; i < argc; i++) w[i] = UNP(args[i]);
    CallFrame *fp = vm->fp;
    if (!ibex_try_call_builtin_extra(vm, cage, bid, w, argc, &r)) r = ibex_aot_super(vm, bid, w, argc, UNP(top[-1].v));
    vm->fp = fp; vm->record_box_floor = 0;
    return ln_ret(vm, r);
}
/* `cv` is the method `push` of `o` as a rule. */
LN_NI uint32_t ln_push_all(LRoot *top, uint32_t cv, uint32_t o, const uint32_t *args, uint32_t argc) {
    LN_VM;
    uint32_t i = 0, n = SV_EMPTY;
    if (LIKELY(cv == ln_fn[LQ_push]) && LIKELY(ln_kind(cage, o, CELL_ARRAY)) && LN_STANDARD(o, LQ_push)) {
        uint64_t h = LH(o);
        uint32_t st = LF(o + OFF_ARR_STORAGE);
        n = (uint32_t)(h >> 32);
        if (LIKELY((h & (UINT64_C(0xf8000000ffff00ff) | FLAG_FROZEN | FLAG_ARRAY_HAS_INDEX_PROPS)) == (CELL_ARRAY | (1u << 16))) && LIKELY(n + argc <= LH(st) >> 32) && LIKELY(ln_young(vm, st))) {
            /* `ln_extend_far` gives up the boxes of numbers. */
            for (; i < argc && LIKELY(TAG(args[i]) != STAG_BOXED_DOUBLE); i++) LF(st + OFF_SVA_SLOTS + (n + i) * 4u) = args[i];
            if (LIKELY(i == argc)) {
                LF(st + OFF_SVA_LEN) = n + argc;
                LH(o) = h + ((uint64_t)argc << 32);
                return SMI(n + argc);
            }
            while (i != 0) LF(st + OFF_SVA_SLOTS + (n + --i) * 4u) = SV_EMPTY;
        }
    }
    if (LIKELY(cv == ln_fn[LQ_push]) && LIKELY(ln_kind(cage, o, CELL_ARRAY))) while (i < argc && (n = lq_push(o, args[i])) != SV_EMPTY) i++;
    /* What is in the array stays there: the builtin appends the rest. */
    return LIKELY(i == argc) ? n : ln_calln(top, cv, o, args + i, argc - i);
}
/* `o.push(a0, a1)` */
LN_NI uint32_t ln_method_push(LRoot *top, uint32_t o, uint32_t a0, uint32_t a1, LMeth *m, uint32_t argc) {
    LN_VM;
    if (UNLIKELY(!ln_method_of(cage, o, CELL_ARRAY, LQ_push))) return ln_callprop_any(vm, top, o, a0, a1, m, argc);
    top[0].v = a0; top[1].v = a1;
    return ln_push_all(top + 2, ln_fn[LQ_push], o, &top->v, argc);
}
LN_NI uint32_t ln_append_steps(LRoot *top);
LN_NI uint32_t ln_builtin_slow(LRoot *top, uint32_t bid, const uint32_t *args, uint32_t argc) {
    LN_VM;
    ENTER();
    uint64_t w[LN_MAX_ARGS] = { 0 }, r = ETAG_UNDEFINED;
    for (uint32_t i = 0; i < argc; i++) w[i] = UNP(args[i]);
    int hit = bid == 407u && ibex_try_object_rest_fast(vm, cage, w, argc, &r);
    if (!hit && argc <= 4u) {
        for (uint32_t i = argc; i < 4u; i++) w[i] = ETAG_UNDEFINED;
        if (bid == 549u) hit = (w[0] & PTAG_MASK) != PTAG_OBJECT ? (r = w[0], 1) : 0;
        else if (bid == 14u && argc == 1u && (w[0] & PTAG_MASK) == PTAG_OBJECT) { r = w[0]; hit = 1; }
        else if (bid == 409u || bid == BID_REFLECT_APPLY) hit = ibex_try_call_native_fast(vm, cage, bid, ETAG_UNDEFINED, w, argc, &r);
        else if (bid == 572u) hit = ibex_try_await_promise_pending_fast(vm, cage, w, argc, &r);
        else if (bid == 14u || bid == 170u || bid == 250u || bid == 410u || bid == 411u || bid == 568u || bid == 571u || bid == 574u || bid == 575u)
            hit = argc <= 3u && ibex_try_call_builtin_extra(vm, cage, bid, w, argc, &r);
    }
    if (!hit && bid == 411u && args == &top[-2].v) {
        uint32_t done = ln_append_steps(top);
        if (done != SV_FALSE) return done == SV_TRUE ? SV_UNDEFINED : done;
        ENTER();
    }
    if (!hit) {
        CallFrame *fp = vm->fp;
        r = ibex_slow_call_builtin(vm, bid, w, argc);
        vm->fp = fp;
    }
    vm->record_box_floor = 0;
    return ln_ret(vm, r);
}
/* `String.fromCharCode(...list)` for one-byte units, which the interpreter charges like a call with a list. */
LN_LEAF_STORE uint32_t ln_text_of(uint32_t f, uint32_t list) {
    LN_VM;
    if (!ln_is_native(cage, f, BID_STRING_FROM_CHAR_CODE) || ln_plain_array(vm, list, SV_TRUE) != SV_TRUE) return SV_EMPTY;
    uint32_t n = (uint32_t)(LH(list) >> 32), st = LF(list + OFF_ARR_STORAGE), wide = (uint32_t)LH(list) >> 16 == 0, all = 0, p;
    if (n - 1u > 255u || st == 0 || n > LF(st + OFF_SVA_LEN) || !can_charge_native_apply(vm, n) || (p = ln_bump(vm, (OFF_STR_INLINE_DATA + n + 7u) & ~7u)) == 0) return SV_EMPTY;
    for (uint32_t i = 0; i < n; i++) {
        uint32_t c = 256u, v;
        if (wide) { double d = u64_to_f64(LW(st + OFF_SVA_SLOTS + i * 8u)); if (d >= 0.0 && d < 256.0) c = (uint32_t)d; }
        else c = TAG(v = LF(st + OFF_SVA_SLOTS + i * 4u)) == STAG_SMI ? v >> 3 : 256u;
        all |= c;
        cage[p + OFF_STR_INLINE_DATA + i] = (uint8_t)c;
    }
    /* What was written there is free space again. */
    if (all > 255u) { vm->nursery_ptr = p; return SV_EMPTY; }
    charge_native_apply(vm, n);
    if (n == 1u && all < 128u && vm->ascii_chars[all] != 0) { vm->nursery_ptr = p; return vm->ascii_chars[all] | STAG_STRING; }
    LH(p) = CELL_STRING_INLINE | ((uint64_t)n << 32); LW(p + 8u) = (uint64_t)n << 32;
    return p | STAG_STRING;
}
extern uint64_t ibex_slow_generator_proto(VmState *vm, uint64_t it, uint64_t cl) IBEX_COLD;
/* Give the iterator that the generator function `cl` returns its prototype. */
LN_NI uint32_t ln_generator(LRoot *top, uint32_t it, uint32_t cl) {
    LN_VM;
    ENTER();
    uint64_t r;
    if (!ibex_try_set_generator_proto_fast(vm, cage, UNP(it), UNP(cl), &r)) r = ibex_slow_generator_proto(vm, UNP(it), UNP(cl));
    return ln_ret(vm, r);
}
LN_NI uint32_t ln_builtin(LRoot *top, uint32_t bid, const uint32_t *args, uint32_t argc) {
    LN_VM;
    uint32_t r;
    if (bid == BID_REFLECT_APPLY && argc == 3u && (ln_spread(vm, top, args[0], args[1], args[2], &r) || (r = ln_text_of(args[0], args[2])) != SV_EMPTY)) return r;
    return ln_builtin_slow(top, bid, args, argc);
}

/* A new array with what an iteration of `list` gives. */
LN_NI uint32_t ln_listed(LRoot *top, uint32_t list) {
    LN_VM;
    top[1].v = list;
    uint32_t arr = ln_new_array(top + 2, 4u);
    if (arr == SV_EMPTY) return arr;
    top[0].v = arr;
    return ln_builtin_slow(top + 2, 411u, &top->v, 2u) == SV_EMPTY ? SV_EMPTY : top[0].v;
}

/* @ref LLP 0004#filtered-property-copies — what a copy loop does with an object of the layout `key`, until the next
 * flush: the shape of the result and the slots, as `ibex_aot_copy_layout` tells them, and how many names it visits.
 * A layout that has no plan after four visits gets none. */
typedef struct { uint64_t key; uint32_t age, shape, slots; uint16_t names, tries; } LPlan;
typedef struct { uint64_t site; const uint32_t *excluded; uint32_t count; LPlan plan[64]; } LCopy;
LN_IN LPlan *ln_plan(LCopy *c, uint64_t key) { return &c->plan[(key >> 32) & 63u]; }
LN_LEAF_STORE int lq_copy(LCopy *c, uint32_t from, uint32_t to, uint32_t method) {
    LN_VM;
    if (UNLIKELY(TAG(from) != 0)) return 0;
    uint64_t h = LH(from) & LMASK;
    const LPlan *p = ln_plan(c, h);
    uint32_t proto = LF(from + OFF_OBJ_PROTO), n = p->slots & 255u, slots = p->slots >> 8, bad = 0;
    if (UNLIKELY(p->key != h) || UNLIKELY(p->age != ln_age) || UNLIKELY(p->names == 0) || (UNLIKELY(proto != vm->object_proto) && proto != 0) || UNLIKELY(!ln_tests_own(cage, method))
        || UNLIKELY(!ln_young(vm, to)) || UNLIKELY(LH(to) != ((uint64_t)vm->empty_shape_id << 32 | 4u << 16 | CELL_OBJECT)) || UNLIKELY(vm->fuel_budget_left <= p->names)) return 0;
    for (uint32_t j = 0; j < n; j++, slots >>= 4) {
        uint32_t v = LF(from + OFF_OBJ_SLOTS + (slots & 15u) * 4u);
        bad |= TAG(v) == STAG_BOXED_DOUBLE || v == SV_EMPTY;
        LF(to + OFF_OBJ_SLOTS + j * 4u) = v;
    }
    if (UNLIKELY(bad)) {
        for (uint32_t j = 0; j < n; j++) LF(to + OFF_OBJ_SLOTS + j * 4u) = SV_EMPTY;
        return 0;
    }
    LH(to) = (uint32_t)LH(to) | (uint64_t)p->shape << 32;
    vm->fuel_budget_left -= p->names - 1u;
    return 1;
}
LN_NI int ln_copy(LCopy *c, uint32_t from, uint32_t to, uint32_t method) {
    LN_VM;
    if (TAG(from) != 0 || (uint8_t)LH(from) != CELL_OBJECT || vm->for_in_clean_epoch != vm->proto_epoch || vm->object_proto == 0 || LF(vm->object_proto + OFF_OBJ_PROTO) != 0) return 0;
    uint64_t h = LH(from) & LMASK;
    const ForInCacheEntry *keys = &vm->for_in_cache[(h >> 32) & 255u];
    LPlan *p = ln_plan(c, h);
    if (p->key != h || p->age != ln_age) *p = (LPlan){ .key = h, .age = ln_age };
    if (p->names != 0 || p->tries == 4u || keys->shape_id != h >> 32 || keys->count - 1u >= 16u) return 0;
    uint64_t plan = ibex_aot_copy_layout(vm, c->site, (uint32_t)(h >> 32), (uint32_t)(LH(vm->object_proto) >> 32), c->excluded, c->count);
    p->tries++;
    p->shape = (uint32_t)(plan >> 32); p->slots = (uint32_t)plan;
    if (p->shape == 0) return 0;
    for (uint32_t j = 0, s = p->slots >> 8; j < (p->slots & 255u); j++, s >>= 4) if ((s & 15u) >= (uint32_t)h >> 16) return 0;
    p->names = (uint16_t)keys->count;
    return lq_copy(c, from, to, method);
}

LN_NI uint32_t ln_iter_open(LRoot *top, uint32_t v) {
    LN_VM;
    ENTER();
    uint64_t r;
    if (!ibex_try_iter_open_fast(vm, cage, UNP(v), &r)) r = ibex_slow_iter_open(vm, UNP(v));
    return ln_ret(vm, r);
}
/* What stands for the end of an iteration. Of the numbers below 8 only `SMI(0)` is a value. */
#define LN_END 6u
/* The value of a step, the target of its iterator, where the element after it is, with a mark if there are two slots
 * to each, and how many follow. */
typedef struct { uint32_t v, of, at, left; } LStep;
/* The next element of an array, or the next live entry of a collection, as `ibex_try_iter_next_raw` finds it.
 * The slots of an iterator are its target, position, kind and the entries that the position belongs to. The kind
 * tells the kind of the target too. */
LN_LEAF_STORE LStep lq_step(uint32_t it, uint32_t next) {
    LN_VM;
    LStep r = { SV_EMPTY, 0, 0, 0 };
    if (!ln_is_native(cage, next, 409u) || TAG(it) != 0 || (uint8_t)LH(it) != CELL_OBJECT || LH(it) >> 32 != vm->iter_obj_shape) return r;
    uint32_t o = LF(it + OFF_OBJ_SLOTS), at = LF(it + OFF_OBJ_SLOTS + 4u), kind = LF(it + OFF_OBJ_SLOTS + 8u), i = at >> 3, n;
    if (TAG(o) != 0 || (at & 0x80000007u) != STAG_SMI) return r;
    _Static_assert(OFF_ARR_STORAGE == OFF_COLL_ENTRIES, "one place for elements and entries");
    uint32_t st = LF(o + OFF_ARR_STORAGE), pair = kind != SMI(0) && kind != SMI(7), value = kind == SMI(5);
    if (kind == SMI(0)) {
        uint64_t h = LH(o);
        if ((h & (0xffu | FLAG_ARRAY_HAS_INDEX_PROPS)) != CELL_ARRAY || ((uint32_t)h >> 16) - 1u > 1u || LF(o + OFF_ARR_PROPS) != 0) return r;
        n = (uint32_t)(h >> 32);
        if (i < n) {
            uint32_t room = LF(st + OFF_SVA_LEN);
            if (st == 0 || i >= room || (r.v = LF(st + OFF_SVA_SLOTS + i * 4u)) == SV_EMPTY) return r;
            if (n > room) n = room;
        }
    } else {
        /* Keys, values and entries of a Map, values of a Set. The runtime charges for 64 deleted ones in a row. */
        uint32_t end = i + 64u, p;
        if (kind - SMI(4) > SMI(7) - SMI(4) || LF(it + OFF_OBJ_SLOTS + 12u) != (st | STAG_CELL)) return r;
        const uint32_t *e = (const uint32_t *)(const void *)(cage + st + OFF_SVA_SLOTS);
        for (n = LF(st + OFF_SVA_LEN) >> pair; i < n && e[i << pair] == SV_EMPTY;) if (++i == end) return r;
        if (i < n && kind == SMI(6)) {
            if ((p = ln_bump(vm, LN_ARRAY_SIZE(2u))) == 0) return r;
            LF(it + OFF_OBJ_SLOTS + 4u) = SMI(i + 1u);
            r.v = ln_make_array(vm, p, e + i * 2u, 2u, 2u);
            return r;
        }
        if (i < n) r.v = e[(i << pair) + value];
    }
    if (i >= n) {
        LF(it + OFF_OBJ_SLOTS) = LF(it + OFF_OBJ_SLOTS + 12u) = SV_UNDEFINED;
        LF(it + OFF_OBJ_SLOTS + 8u) = kind | 256u << 3;
        r.v = LN_END;
        return r;
    }
    LF(it + OFF_OBJ_SLOTS + 4u) = SMI(i + 1u);
    r.of = o; r.left = n - i - 1u;
    r.at = (st + OFF_SVA_SLOTS + (((i + 1u) << pair) + value) * 4u) | pair;
    return r;
}
/* What a loop knows about its iterator until the next call: where the next element is, how many there are, and the slot
 * that still has to hold the same storage. Free room holds SV_EMPTY, so only more elements can be news. */
typedef struct { uint32_t at, left, slot, storage; } LSteps;
LN_IN uint32_t ln_step(const VmState *vm, uint32_t it, uint32_t next, LSteps *e) {
    uint8_t *cage = LN_CAGE;
    uint32_t v;
    if (LIKELY(e->left != 0) && LIKELY(LF(e->slot) == e->storage) && LIKELY((v = LF(e->at & ~1u)) != SV_EMPTY)) {
        e->at += 4u << (e->at & 1u); e->left--;
        LF(it + OFF_OBJ_SLOTS + 4u) += 8u;
        return v;
    }
    LStep s = lq_step(it, next);
    *e = (LSteps){ s.at, s.left, s.of + OFF_ARR_STORAGE, LF(s.of + OFF_ARR_STORAGE) };
    return s.v;
}
/* A property that the runtime would read itself, which does not charge for a getter. */
LN_NI uint32_t ln_get_within(LRoot *top, uint32_t o, uint32_t atom) {
    LN_VM;
    uint64_t key = ln_key(vm, o);
    uint32_t v = ln_read(vm, o, ln_tag(key, atom));
    if (LIKELY(v != SV_EMPTY)) return v;
    ENTER();
    Pic4 pic = { 0 };
    uint64_t r = ibex_slow_get_by_id_dispatch(vm, UNP(o), atom, &pic, NULL);
    if (vm->status == DISPATCH_OK) ln_share(atom, key, &pic);
    return ln_ret(vm, r);
}
extern uint32_t ibex_slow_iter_extract_result(VmState *vm, uint64_t result, uint64_t *out) IBEX_COLD;
/* The next value of an iterator. */
LN_NI uint32_t ln_iter_next(LRoot *top, uint32_t it, uint32_t next) {
    LN_VM;
    uint64_t v = ETAG_UNDEFINED;
    uint32_t done, r;
    LFn f = LN_STACK_FULL(top) ? NULL : ln_quickly(vm, next);
    if (f != NULL) {
        /* The runtime does not charge for this call. */
        vm->fuel_budget_left++;
        if ((r = f(top, next, it, SV_UNDEFINED, SV_UNDEFINED, SV_UNDEFINED, SV_UNDEFINED)) == SV_EMPTY) return r;
        if (LIKELY(TAG(r) == 0) && LIKELY(LN_DONE != UINT32_MAX && LN_VALUE != UINT32_MAX)) {
            top[0].v = r;
            if ((done = ln_get_within(top + 1, r, LN_DONE)) == SV_EMPTY) return done;
            return ln_truthy(vm, done, 1, 1, 1) ? LN_END : ln_get_within(top + 1, top[0].v, LN_VALUE);
        }
        ENTER();
        done = ibex_slow_iter_extract_result(vm, UNP(r), &v);
    } else {
        ENTER();
        int k = ibex_try_iter_next_raw(vm, cage, UNP(it), UNP(next), &v);
        done = k != 0 ? k == 2 : ibex_slow_iter_next(vm, UNP(it), UNP(next), &v);
    }
    return vm->status != DISPATCH_OK ? SV_EMPTY : done ? LN_END : ln_pack(vm, v);
}
LN_NI uint32_t ln_iter_close(LRoot *top, uint32_t it, uint32_t flags) {
    LN_VM;
    ENTER();
    if (ibex_try_iter_close_fast(vm, cage, UNP(it))) return ln_ret(vm, ETAG_UNDEFINED);
    /* The runtime tells where such iterators have their own method, and does not charge for its call. */
    const ByValEntry *e = flags == 0 && TAG(it) == 0 && (uint8_t)LH(it) == CELL_OBJECT ? inline_by_val_get_raw_4way(vm->by_val_get, (uint32_t)(LH(it) >> 32), 0xfffffff7u) : NULL;
    uint64_t m, dummy;
    LFn f = e != NULL && !LN_STACK_FULL(top) && inline_read_own_slot(cage, cage + it, (uint32_t)LH(it) >> 16, e->slot_kind, &m) && (m & PTAG_MASK) == PTAG_OBJECT ? ln_quickly(vm, (uint32_t)m) : NULL;
    if (f != NULL) {
        vm->fuel_budget_left++;
        uint32_t r = f(top, (uint32_t)m, it, SV_UNDEFINED, SV_UNDEFINED, SV_UNDEFINED, SV_UNDEFINED);
        if (r == SV_EMPTY || LIKELY(TAG(r) == 0)) return r;
        ENTER();
        (void)ibex_slow_iter_extract_result(vm, UNP(r), &dummy);
        return SV_EMPTY;
    }
    ibex_slow_iter_close(vm, UNP(it), flags);
    return ln_ret(vm, ETAG_UNDEFINED);
}
/* Append to the array in `top[-2]` what the value in `top[-1]` gives when that is its own iterator, like the one of a
 * generator. SV_FALSE when it is something else. */
LN_NI uint32_t ln_append_steps(LRoot *top) {
    LN_VM;
    uint32_t it = top[-1].v, v;
    uint64_t r;
    if (LN_NEXT == UINT32_MAX || TAG(it) != 0 || (uint8_t)LH(it) != CELL_OBJECT || LH(it) >> 32 == vm->iter_obj_shape || !ibex_try_iter_open_fast(vm, cage, UNP(it), &r) || r != UNP(it)) return SV_FALSE;
    if ((v = ln_get_within(top, it, LN_NEXT)) == SV_EMPTY) return v;
    for (top[0].v = v; (v = ln_iter_next(top + 1, top[-1].v, top[0].v)) != LN_END;)
        if (v == SV_EMPTY || ln_push(top + 1, top[-2].v, v) == SV_EMPTY) return SV_EMPTY;
    return SV_TRUE;
}
LN_NI uint32_t ln_define(LRoot *top, uint32_t o, uint32_t k, uint32_t v, uint32_t flags) {
    LN_VM;
    ENTER();
    if (flags != 0x1cu || !ibex_try_create_data_prop_fast(vm, cage, UNP(o), UNP(k), UNP(v)))
        ibex_slow_define_own(vm, UNP(o), UNP(k), UNP(v), flags);
    return ln_ret(vm, ETAG_UNDEFINED);
}
/* An object with the properties of `l`, which the caller sets next. The first one leaves its header there. */
typedef struct { LGuard g; const uint32_t *names; } LLiteral;
LN_LEAF_STORE uint32_t ln_new_known(const LLiteral *l, uint32_t cap_count) {
    LN_VM;
    uint32_t cap = cap_count >> 16, count = cap_count & 0xffffu;
    uint32_t p = l->g.key == 0 ? 0 : ln_bump(vm, (16u + cap * 4u + 7u) & ~7u);
    if (UNLIKELY(p == 0)) return SV_EMPTY;
    LH(p) = l->g.key;
    LW(p + 8u) = (uint64_t)vm->object_proto << 32;
    for (uint32_t i = count; i < cap; i++) { LF(p + 16u + i * 4u) = SV_EMPTY; __asm__("" : : : "memory"); }
    return p;
}
LN_COLD uint32_t ln_new_known_slow(LRoot *top, LLiteral *l, uint32_t cap, uint32_t count) {
    LN_VM;
    uint32_t k;
    if ((top[0].v = ln_new_object_slow(top, cap)) == SV_EMPTY) return SV_EMPTY;
    for (uint32_t i = 0; i < count; i++) {
        if ((k = ln_str(top + 1, l->names[i])) == SV_EMPTY || ln_define(top + 1, top[0].v, k, SMI(i), 0x1cu) == SV_EMPTY) return SV_EMPTY;
        if (LN_STRESS && LF(top[0].v + 16u + i * 4u) != SMI(i)) __builtin_trap();
    }
    l->g.key = LH(top[0].v) & LMASK;
    ln_hold(&l->g);
    ln_remember(vm, top[0].v);
    return top[0].v;
}
/* `a instanceof b` for a function that the runtime has met with this shape of its properties, as in `ibex_rt_instanceof_fast`. */
LN_LEAF_STORE uint32_t lq_instanceof(uint32_t a, uint32_t b) {
    LN_VM;
    if (UNLIKELY(TAG(b) != 0)) return SV_EMPTY;
    uint64_t h = LH(b), ph;
    if (UNLIKELY((uint8_t)h != CELL_CLOSURE) && ((uint8_t)h != CELL_NATIVE_FN || h >> 32 == BID_BOUND_CALLBACK)) return SV_EMPTY;
    uint32_t props = LF(b + 16u), shape = (uint32_t)((ph = LH(props)) >> 32), want, at;
    const InstanceOfEntry *e = &vm->instanceof_cache[INSTANCEOF_CACHE_INDEX(shape)];
    if (UNLIKELY((uint8_t)ph != CELL_OBJECT) || UNLIKELY(e->rhs_props_shape != shape) || UNLIKELY(e->proto_epoch != vm->proto_epoch) || UNLIKELY(e->rhs_proto != LF(b + 8u))) return SV_EMPTY;
    if (TAG(a) != 0) return SV_FALSE;
    want = LIKELY(e->proto_slot < (uint32_t)ph >> 16) ? LF(props + OFF_OBJ_SLOTS + e->proto_slot * 4u) : ln_overflow_slot(cage, props, OFF_OBJ_SLOTS + (e->proto_slot - ((uint32_t)ph >> 16)) * 4u);
    if (UNLIKELY(TAG(want) != 0)) return SV_EMPTY;
    at = (uint8_t)LH(a);
    if (LIKELY(at == CELL_OBJECT)) at = LF(a + OFF_OBJ_PROTO);
    else if (at == CELL_ARRAY || at == CELL_CLOSURE || at == CELL_NATIVE_FN || at == CELL_MAP || at == CELL_SET || at == CELL_REGEXP) at = LF(a + 8u);
    else return SV_EMPTY;
    for (uint32_t hops = 0; hops < 8u; hops++) {
        if (at == want) return SV_TRUE;
        if (at == 0) return SV_FALSE;
        if (UNLIKELY((uint8_t)LH(at) != CELL_OBJECT)) return SV_EMPTY;
        at = LF(at + OFF_OBJ_PROTO);
    }
    return SV_EMPTY;
}
LN_NI uint32_t ln_instanceof(LRoot *top, uint32_t a, uint32_t b) {
    LN_VM;
    ENTER();
    uint32_t r;
    if (!ibex_rt_instanceof_fast(vm, cage, UNP(a), UNP(b), &r)) r = ibex_slow_instanceof(vm, UNP(a), UNP(b));
    return ln_ret(vm, ETAG_BOOL | r);
}
LN_NI uint32_t ln_in(LRoot *top, uint32_t k, uint32_t o) {
    LN_VM;
    uint32_t v = lq_in(o, k);
    if (LIKELY(v != SV_EMPTY)) return v;
    ENTER();
    uint64_t r;
    if (ibex_try_in_obj_str_fast(vm, cage, UNP(k), UNP(o), &r)) return ln_pack(vm, r);
    if (inline_in_dense_array(vm, cage, UNP(k), UNP(o))) return SV_TRUE;
    r = ETAG_BOOL | ibex_slow_in(vm, UNP(k), UNP(o));
    return ln_ret(vm, r);
}
LN_NI uint32_t ln_delete(LRoot *top, uint32_t o, uint32_t k) { LN_VM; ENTER(); uint32_t r = ibex_slow_delete_by_val(vm, UNP(o), UNP(k)); return ln_ret(vm, ETAG_BOOL | r); }
LN_NI uint32_t ln_delete_id(LRoot *top, uint32_t o, uint32_t atom) { LN_VM; ENTER(); uint32_t r = ibex_slow_delete_by_id(vm, UNP(o), atom); return ln_ret(vm, ETAG_BOOL | r); }
LN_NI uint32_t ln_new_with_proto(LRoot *top, uint32_t proto, uint32_t cap) { LN_VM; ENTER(); return ln_ret(vm, ibex_slow_new_object_proto(vm, UNP(proto), cap)); }
LN_COLD uint32_t ln_throw(uint32_t v) { LN_VM; vm->exception = UNP(v); vm->status = DISPATCH_THROW; return SV_EMPTY; }
LN_COLD uint32_t ln_throw_error(LRoot *top, uint32_t kind, uint32_t msg) {
    LN_VM;
    ENTER(); ibex_slow_throw_error(vm, kind, msg); if (vm->status == DISPATCH_OK) vm->status = DISPATCH_THROW; return SV_EMPTY;
}
LN_COLD uint32_t ln_require(LRoot *top) { LN_VM; ENTER(); ibex_slow_require_object(vm); return ln_ret(vm, ETAG_UNDEFINED); }
/* Take the exception over in a handler. */
LN_COLD uint32_t ln_catch(LRoot *top) {
    LN_VM;
    ENTER();
    vm->status = DISPATCH_OK;
    return ln_pack(vm, vm->exception);
}

/* The slice of fuel ran out. */
LN_COLD uint32_t ln_refill(LRoot *top) {
    LN_VM;
    ENTER();
    uint32_t b = ibex_slow_budget(vm);
    vm->fuel_budget_left = b;
    return b == 0 ? SV_EMPTY : SV_UNDEFINED;
}
/* Take `n` units one after another. */
LN_COLD uint32_t ln_spend(LRoot *top, uint32_t n) {
    LN_VM;
    for (; n != 0; n--) if (UNLIKELY(--vm->fuel_budget_left == 0) && ln_refill(top) == SV_EMPTY) return SV_EMPTY;
    return SV_UNDEFINED;
}
extern void ibex_aot_settle(VmState *vm) IBEX_COLD;
/* The same at the start of a function, where nothing is known yet that a collection would end. A program that
 * allocates little would keep its functions in the nursery for good, so it collects here. */
LN_COLD uint32_t ln_refill_first(LRoot *top) {
    LN_VM;
    if (ln_refill(top) == SV_EMPTY) return SV_EMPTY;
    if (ln_unsettled <= 4096u) return SV_UNDEFINED;
    ln_unsettled = 0;
    ibex_aot_settle(vm);
    return vm->status == DISPATCH_OK ? SV_UNDEFINED : SV_EMPTY;
}

/* Half of the native stack of this thread stays free for the runtime, which bounds its own nesting by count. */
static _Thread_local uintptr_t ln_stack_low;
LN_COLD uintptr_t ln_stack_bound(void) {
#if defined(__APPLE__)
    size_t size = pthread_get_stacksize_np(pthread_self());
    return (uintptr_t)pthread_get_stackaddr_np(pthread_self()) - size + size / 2u;
#elif defined(__linux__)
    extern int pthread_getattr_np(pthread_t, pthread_attr_t *);
    pthread_attr_t attr; void *low; size_t size;
    if (pthread_getattr_np(pthread_self(), &attr) == 0) {
        int known = pthread_attr_getstack(&attr, &low, &size) == 0;
        pthread_attr_destroy(&attr);
        if (known) return (uintptr_t)low + size / 2u;
    }
#endif
    return (uintptr_t)__builtin_frame_address(0) - (128u << 10);
}
/* The VM that the learned shapes of this unit belong to.
 * shortcut: any other VM, and this one after a realm reset, runs ordinary code; clear the tables if such hosts need the speed. */
extern uint32_t ibex_aot_lean_allowed(VmState *vm);
static uint32_t ln_serial;
LN_NI int ln_claim(VmState *vm) {
    uint32_t serial = ibex_aot_lean_allowed(vm), none = 0;
    return serial != 0 && (__atomic_load_n(&ln_serial, __ATOMIC_RELAXED) == serial
        || __atomic_compare_exchange_n(&ln_serial, &none, serial, 0, __ATOMIC_RELAXED, __ATOMIC_RELAXED));
}
/* Arguments that need a box or an array. Each of them can collect, so finish them before reading any back. */
LN_NI uint32_t ln_run_boxed(CallFrame *fp, const LEntry *f, uint32_t *base) {
    LN_VM;
    uint32_t n = f->params, *low = base;
    vm->lean_sp = base;
    if (f->flat & 1u) for (uint32_t i = f->rest - 1u; i < fp->argc; i++) {
        if ((*base = ln_pack(vm, fp->regs[i])) == SV_EMPTY) return SV_EMPTY;
        vm->lean_sp = ++base;
    }
    for (uint32_t i = 0; i < n + 2u; i++) {
        uint64_t w = i < n ? fp->regs[i] : i == n ? fp->closure : fp->this_val;
        if ((f->flat & 1u) && i + 1u == n) w = f64_to_u64((double)(base - low));
        else if (UNLIKELY(f->rest && i + 1u == n) && !ibex_try_new_rest_array_fast(vm, cage, fp, f->rest - 1u, &w)) {
            vm->fp = fp;
            w = ibex_slow_new_rest_array(vm, f->rest - 1u);
            if (vm->status != DISPATCH_OK) return SV_EMPTY;
        }
        uint32_t v = ln_pack(vm, w);
        if (UNLIKELY(v == SV_EMPTY)) return v;
        base[i] = v; vm->lean_sp = base + i + 1u;
    }
    uint32_t a[4], cl = base[n], tv = base[n + 1u];
    for (uint32_t i = 0; i < 4u; i++) a[i] = i < n ? base[i] : SV_UNDEFINED;
    for (uint32_t i = 4u; i < n; i++) base[i - 4u] = base[i];
    vm->fuel_budget_left++;
    return f->fn((LRoot *)base, cl, tv, a[0], a[1], a[2], a[3]);
}
/* Run a function for the published frame `fp`, with the state of the VM in place. */
LN_NI int32_t ln_run(CallFrame *fp, uint64_t *out, const LEntry *f) {
    LN_VM;
    uint32_t *sp = vm->lean_sp, *base = sp + 1, n = f->params, a[4] = { SV_UNDEFINED, SV_UNDEFINED, SV_UNDEFINED, SV_UNDEFINED }, cl, tv, i = 0;
    *out = ETAG_UNDEFINED;
    if (LN_STACK_FULL((LRoot *)base)) return ibex_slow_stack_overflow(vm);
    vm->record_box_floor = 0;
    *sp = LN_MARK((uint32_t)(fp - vm->frames_base), 1u);
    if (LIKELY(n <= 4u) && LIKELY(f->rest == 0) && pack_sv_noalloc(fp->closure, &cl) && LIKELY(pack_sv_noalloc(fp->this_val, &tv))) while (i < n && LIKELY(pack_sv_noalloc(fp->regs[i], &a[i]))) i++;
    else i = UINT32_MAX;
    uint32_t r;
    /* The caller has already paid for the entry. */
    if (LIKELY(i == n)) { vm->fuel_budget_left++; r = f->fn((LRoot *)base, cl, tv, a[0], a[1], a[2], a[3]); }
    else r = ln_run_boxed(fp, f, base);
    vm->lean_sp = sp;
    vm->fp = fp;
    if (UNLIKELY(r == SV_EMPTY)) return vm->status;
    *out = UNP(r);
    return DISPATCH_OK;
}
/* Enter this unit from a published frame. */
LN_NI int32_t ln_enter(VmState *vm, CallFrame *fp, uint64_t *out, IbexAotFn old, uint32_t fn, uint32_t consts) {
    const LEntry *f = &ln_tab[fn];
    if (UNLIKELY(vm->fuel_remaining_u64 != UINT64_MAX || (!LN_STRESS && vm->gc_stress) || ((f->flat & 1u) && fp->argc > LN_MAX_ARGS) || f->fn == NULL || (f->flags & FUNC_FLAG_DERIVED_CTOR)
        || (vm->lean_owner != NULL && vm->lean_owner != &ln_unit))) return old(vm, fp, out);
    if (vm->lean_owner == NULL || vm->lean_sp == vm->lean_base + consts) {
        if (UNLIKELY(!ln_claim(vm))) return old(vm, fp, out);
        if (vm->lean_owner == NULL) memset(vm->lean_base, 0, consts * 4u);
        vm->lean_owner = &ln_unit;
        if (ln_stack_low == 0) ln_stack_low = ln_stack_bound();
        vm->lean_limit = ln_stack_low;
        vm->lean_sp = vm->lean_base + consts;
    }
#ifdef LN_REGS
    uint64_t a, b;
    __asm__ volatile("mov %0, x28\n\tmov %1, x27\n\tmov x28, %2\n\tmov x27, %3"
        : "=&r"(a), "=&r"(b) : "r"(vm), "r"(vm->cage_base) : "memory");
    int32_t st = ln_run(fp, out, f);
    __asm__ volatile("mov x28, %0\n\tmov x27, %1" : : "r"(a), "r"(b) : "memory");
    return st;
#else
    ln_state = vm;
    return ln_run(fp, out, f);
#endif
}
