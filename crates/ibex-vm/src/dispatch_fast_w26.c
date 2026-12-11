/*
 * Wave 25d C fast-path helpers (`dispatch_fast_w26.c`):
 *   1. `ibex_try_coll_iter_create_fast`: leaf 5-arg zero-spill Map/Set/Array iterator creation
 *      (`BID_MAP_KEYS/VALUES/ENTRIES`, `BID_SET_VALUES`, `BID_ARRAY_VALUES`), bypassing
 *      `ibex_try_call_coll_fast`'s `0xf8`-byte stack frame (MiniSearch `createPath`/`fuzzySearch`).
 *   2. `ibex_try_string_at_fast`: pure-C `String.prototype.at(i)` (`BID_STRING_AT = 295`)
 *      with single-byte ASCII cache + 1-char UTF-16/Latin-1 nursery alloc.
 *   3. `ibex_try_fn_call_fast`: zero-copy `Function.prototype.call` / `apply` / `Reflect.apply`
 *      for both `CELL_CLOSURE` (unpacking apply arrays straight into `new_regs`, zero 128B stack
 *      buffer!) and `CELL_NATIVE_FN` (including chained `.call`/`.apply`, `Array.prototype.at`,
 *      `String.prototype.at`, `String.fromCharCode`).
 *   4. `ibex_try_coll_lookup_fast`: lean leaf-like helper for `Map.get/has` and `Set.has`
 *      (split out of `ibex_try_call_coll_fast`'s `0xf8`-byte frame).
 */

#include "dispatch_abi.h"
#include "dispatch_fast_inline.h"
#include <string.h>

extern int ibex_try_apply_from_char_code_fast(VmState *vm, uint8_t *cage, uint64_t target, uint64_t arr_v, uint64_t *out_res);
extern int ibex_try_call_coll_obj_fast(VmState *vm, uint8_t *cage, uint32_t bid, uint64_t slow_this, const uint64_t *slow_args, uint32_t slow_argc, uint64_t *out_res);
__attribute__((noinline)) int ibex_try_fn_call_fast(
    VmState *vm, uint8_t *cage, CallFrame *fp, uint64_t *regs, Pic4 *ics,
    const uint8_t *ret_ip, uint8_t dst, uint64_t target,
    const uint64_t *call_args, uint32_t call_argc, int is_apply,
    CallFrame **out_nxt, const uint8_t **out_code, uint64_t *out_native_res
);

int ibex_try_coll_iter_create_fast(
    VmState *vm,
    uint8_t *cage,
    uint32_t bid,
    uint64_t slow_this,
    uint64_t *out_res
) {
    if (__builtin_expect(vm->gc_stress != 0u
        || vm->iter_obj_shape == 0u
        || (slow_this & PTAG_MASK) != PTAG_OBJECT
        || vm->nursery_end < vm->nursery_ptr
        || (vm->nursery_end - vm->nursery_ptr) < 32u, 0)) {
        return 0;
    }
    const uint8_t *tgt = cage + (uint32_t)slow_this;
    uint32_t tmeta; memcpy(&tmeta, tgt, 4);
    uint32_t tk = tmeta & 0xffu;
    uint32_t ikind = 255u, ep = 0u, iproto = 0u;
    if (bid == BID_MAP_KEYS && tk == CELL_MAP) {
        ikind = 4u; iproto = vm->iter_protos[1];
        memcpy(&ep, tgt + 20, 4); ep &= 0x0fffffffu;
    } else if (bid == BID_MAP_VALUES && tk == CELL_MAP) {
        ikind = 5u; iproto = vm->iter_protos[1];
        memcpy(&ep, tgt + 20, 4); ep &= 0x0fffffffu;
    } else if (bid == BID_MAP_ENTRIES && tk == CELL_MAP) {
        ikind = 6u; iproto = vm->iter_protos[1];
        memcpy(&ep, tgt + 20, 4); ep &= 0x0fffffffu;
    } else if (bid == BID_SET_VALUES && tk == CELL_SET) {
        ikind = 7u; iproto = vm->iter_protos[2];
        memcpy(&ep, tgt + 20, 4); ep &= 0x0fffffffu;
    } else if (bid == BID_ARRAY_VALUES && tk == CELL_ARRAY) {
        ikind = 0u; iproto = vm->iter_protos[0];
    }
    if (__builtin_expect(ikind == 255u || iproto == 0u, 0)) return 0;
    uint32_t off = vm->nursery_ptr;
    vm->nursery_ptr = off + 32u;
    uint8_t *io = cage + off;
    uint64_t w0 = (uint64_t)(CELL_OBJECT | (4u << 16)) | ((uint64_t)vm->iter_obj_shape << 32);
    uint64_t w1 = ((uint64_t)iproto) << 32;
    uint32_t s0 = (uint32_t)slow_this, s1 = STAG_SMI;
    uint32_t s2 = (ikind << 3) | STAG_SMI, s3 = (ep << 3) | STAG_SMI;
    uint64_t w2 = (uint64_t)s0 | ((uint64_t)s1 << 32);
    uint64_t w3 = (uint64_t)s2 | ((uint64_t)s3 << 32);
    memcpy(io, &w0, 8);
    memcpy(io + 8, &w1, 8);
    memcpy(io + 16, &w2, 8);
    memcpy(io + 24, &w3, 8);
    *out_res = PTAG_OBJECT | (uint64_t)off;
    return 1;
}

int ibex_try_string_at_fast(
    VmState *vm,
    uint8_t *cage,
    uint64_t slow_this,
    const uint64_t *slow_args,
    uint32_t slow_argc,
    uint64_t *out_res
) {
    if (__builtin_expect((slow_this & PTAG_MASK) != PTAG_STRING, 0)) return 0;
    int64_t rel = 0;
    if (slow_argc >= 1u && slow_args[0] != ETAG_UNDEFINED) {
        if (__builtin_expect(slow_args[0] >= FIRST_TAG_BITS, 0)) return 0;
        double d = u64_to_f64(slow_args[0]);
        if (d != d || d == 0.0) {
            rel = 0;
        } else if (d >= -2147483648.0 && d <= 2147483647.0) {
            rel = (int64_t)(int32_t)d;
        } else {
            return 0;
        }
    }
    const uint8_t *sc = cage + (uint32_t)slow_this;
    uint32_t smeta; memcpy(&smeta, sc, 4);
    const uint8_t *sdata;
    uint32_t slen, sbytes;
    if (__builtin_expect(!str_raw_view(vm, cage, sc, smeta, &sdata, &slen, &sbytes), 0)) return 0;
    int64_t k = (rel >= 0) ? rel : ((int64_t)slen + rel);
    if (k < 0 || k >= (int64_t)slen) {
        *out_res = ETAG_UNDEFINED;
        return 1;
    }
    uint32_t idx = (uint32_t)k;
    uint16_t cu = (smeta & FLAG_TWO_BYTE)
        ? (uint16_t)(sdata[(size_t)idx * 2u] | ((uint16_t)sdata[(size_t)idx * 2u + 1u] << 8))
        : (uint16_t)sdata[idx];
    if (__builtin_expect(cu < 128u && vm->ascii_chars[cu] != 0u, 1)) {
        *out_res = PTAG_STRING | (uint64_t)vm->ascii_chars[cu];
        return 1;
    }
    if (vm->gc_stress != 0u || vm->nursery_end < vm->nursery_ptr
        || (vm->nursery_end - vm->nursery_ptr) < 24u) {
        return 0;
    }
    uint32_t off = vm->nursery_ptr;
    vm->nursery_ptr = off + 24u;
    uint8_t *ns = cage + off;
    if (cu <= 0xffu) {
        uint64_t w0 = (uint64_t)CELL_STRING_INLINE | (1ull << 32);
        uint64_t w1 = 1ull << 32, w2 = (uint64_t)(uint8_t)cu;
        memcpy(ns, &w0, 8); memcpy(ns + 8, &w1, 8); memcpy(ns + 16, &w2, 8);
    } else {
        uint64_t w0 = (uint64_t)(CELL_STRING_INLINE | FLAG_TWO_BYTE) | (1ull << 32);
        uint64_t w1 = 2ull << 32, w2 = (uint64_t)cu;
        memcpy(ns, &w0, 8); memcpy(ns + 8, &w1, 8); memcpy(ns + 16, &w2, 8);
    }
    *out_res = PTAG_STRING | (uint64_t)off;
    return 1;
}

/* Cold helper for `CELL_NATIVE_FN` targets of `.call`/`.apply`/`Reflect.apply` so the hot
 * `CELL_CLOSURE` path in `ibex_try_fn_call_fast` has zero 128-byte `apply_buf[16]` stack frame! */
static __attribute__((noinline)) int ibex_fn_call_native_target(
    VmState *vm,
    uint8_t *cage,
    CallFrame *fp,
    uint64_t *regs,
    Pic4 *ics,
    const uint8_t *ret_ip,
    uint8_t dst,
    uint64_t target,
    uint32_t tbid,
    uint64_t new_this,
    const uint64_t *call_args,
    uint32_t call_argc,
    int is_apply,
    CallFrame **out_nxt,
    const uint8_t **out_code,
    uint64_t *out_native_res
) {
    uint64_t apply_buf[16];
    const uint64_t *new_args = NULL;
    uint32_t new_argc = 0u;
    if (!is_apply) {
        new_args = call_argc >= 1u ? (call_args + 1) : NULL;
        new_argc = call_argc >= 1u ? (call_argc - 1u) : 0u;
    } else if (call_argc >= 2u && call_args[1] != ETAG_UNDEFINED && call_args[1] != ETAG_NULL) {
        if ((call_args[1] & PTAG_MASK) != PTAG_OBJECT) return 0;
        const uint8_t *arr = cage + (uint32_t)call_args[1];
        uint64_t ahdr; memcpy(&ahdr, arr, 8);
        uint32_t ameta = (uint32_t)ahdr, alen = (uint32_t)(ahdr >> 32);
        if ((ameta & 0xffu) == CELL_ARRAY) {
            uint32_t aproto, st_off, aprops;
            memcpy(&aproto, arr + 8, 4); memcpy(&st_off, arr + 12, 4); memcpy(&aprops, arr + 16, 4);
            if (aprops != 0u || (ameta & FLAG_ARRAY_HAS_INDEX_PROPS) != 0u || aproto != vm->array_proto) return 0;
            if (alen > 16u) {
                return ibex_try_apply_from_char_code_fast(vm, cage, target, call_args[1], out_native_res) ? 2 : 0;
            }
            if (alen > 0u) {
                if (st_off == 0u) return 0;
                const uint8_t *st = cage + st_off;
                uint32_t slen; memcpy(&slen, st + 8, 4);
                uint16_t ek = (uint16_t)(ameta >> 16);
                if (ek == 0u) {
                    if (alen > slen) return 0;
                    const double *dp = (const double *)(st + 16);
                    for (uint32_t _i = 0u; _i < alen; _i++) apply_buf[_i] = f64_to_u64(dp[_i]);
                } else if (ek == 1u || ek == 2u) {
                    const uint32_t *sp = (const uint32_t *)(st + 16);
                    for (uint32_t _i = 0u; _i < alen; _i++) {
                        uint32_t sv = (_i < slen) ? sp[_i] : SV_EMPTY;
                        if (sv == SV_EMPTY) {
                            if (ek == 1u || vm->array_push_clean_epoch != vm->proto_epoch) return 0;
                            apply_buf[_i] = ETAG_UNDEFINED;
                        } else {
                            apply_buf[_i] = unpack_sv(cage, sv);
                        }
                    }
                } else return 0;
                new_args = apply_buf;
                new_argc = alen;
            }
        } else if ((ameta & 0xffu) == CELL_OBJECT && (ameta & FLAG_OBJ_NON_CONFIG) != 0u) {
            uint32_t aicap = ameta >> 16;
            if (alen == 0u || aicap < 4u || aicap > 20u || vm->args_shapes[aicap - 4u] != alen) return 0;
            uint32_t ak_found = aicap - 4u;
            const uint32_t *sp = (const uint32_t *)(arr + 16);
            if (sp[ak_found] != ((ak_found << 3) | STAG_SMI)) return 0;
            for (uint32_t _i = 0u; _i < ak_found; _i++) apply_buf[_i] = unpack_sv(cage, sp[_i]);
            new_args = apply_buf;
            new_argc = ak_found;
        } else return 0;
    }
    if ((tbid == BID_FUNCTION_CALL || tbid == BID_FUNCTION_APPLY) && (new_this & PTAG_MASK) == PTAG_OBJECT) {
        return ibex_try_fn_call_fast(vm, cage, fp, regs, ics, ret_ip, dst, new_this, new_args, new_argc, tbid == BID_FUNCTION_APPLY, out_nxt, out_code, out_native_res);
    }
    if (ibex_try_call_native_fast(vm, cage, tbid, new_this, new_args, new_argc, out_native_res)) {
        return 2;
    }
    return 0;
}

/* Exposed for `dispatch.c` and `ibex_aot_call_native_or_hof` so interpreter & AOT share
 * zero-copy `Function.prototype.call` / `apply` / `Reflect.apply` forwarding. */
__attribute__((noinline)) int ibex_try_fn_call_fast(
    VmState *vm,
    uint8_t *cage,
    CallFrame *fp,
    uint64_t *regs,
    Pic4 *ics,
    const uint8_t *ret_ip,
    uint8_t dst,
    uint64_t target,
    const uint64_t *call_args,
    uint32_t call_argc,
    int is_apply,
    CallFrame **out_nxt,
    const uint8_t **out_code,
    uint64_t *out_native_res
) {
    uint64_t new_this = call_argc >= 1u ? call_args[0] : ETAG_UNDEFINED;
    const uint8_t *tc = cage + (uint32_t)target;
    uint64_t thdr; memcpy(&thdr, tc, 8);
    uint8_t tk = (uint8_t)thdr;
    if (__builtin_expect(tk != CELL_CLOSURE, 0)) {
        if (tk == CELL_NATIVE_FN) {
            return ibex_fn_call_native_target(
                vm, cage, fp, regs, ics, ret_ip, dst, target, (uint32_t)(thdr >> 32),
                new_this, call_args, call_argc, is_apply, out_nxt, out_code, out_native_res
            );
        }
        return 0;
    }
    uint32_t tmod; memcpy(&tmod, tc + 20, 4);
    if (__builtin_expect(tmod != vm->cur_module_id, 0)) return 0;
    uint32_t fn_id = (uint32_t)(thdr >> 32);
    if (__builtin_expect(fn_id >= vm->num_funcs, 0)) return 0;
    FuncExecMeta *fm = &vm->funcs[fn_id];
    if (__builtin_expect((fm->flags & FUNC_FLAG_CLASS_CTOR) != 0u || fm->code == NULL, 0)) return 0;
    CallFrame *nxt = fp + 1;
    uint64_t *new_regs = regs + fp->num_regs;
    uint16_t nregs = fm->num_regs;
    uint32_t new_argc = 0u;
    uint16_t fregs = nregs;
    if (!is_apply) {
        new_argc = (call_argc >= 1u) ? (call_argc - 1u) : 0u;
        if (new_argc > (uint32_t)nregs) fregs = (uint16_t)new_argc;
        if (__builtin_expect(nxt >= vm->frames_end || (size_t)(vm->reg_stack_end - new_regs) < (size_t)fregs, 0)) return 0;
        for (uint32_t _i = 0u; _i < new_argc; _i++) new_regs[_i] = call_args[1u + _i];
    } else if (call_argc >= 2u && call_args[1] != ETAG_UNDEFINED && call_args[1] != ETAG_NULL) {
        if (__builtin_expect((call_args[1] & PTAG_MASK) != PTAG_OBJECT, 0)) return 0;
        const uint8_t *arr = cage + (uint32_t)call_args[1];
        uint64_t ahdr; memcpy(&ahdr, arr, 8);
        uint32_t ameta = (uint32_t)ahdr, alen = (uint32_t)(ahdr >> 32);
        if (__builtin_expect((ameta & 0xffu) == CELL_ARRAY, 1)) {
            uint32_t aproto, st_off, aprops;
            memcpy(&aproto, arr + 8, 4); memcpy(&st_off, arr + 12, 4); memcpy(&aprops, arr + 16, 4);
            if (__builtin_expect(aprops != 0u || (ameta & FLAG_ARRAY_HAS_INDEX_PROPS) != 0u
                || aproto != vm->array_proto || alen > 16u, 0)) return 0;
            if (alen > (uint32_t)nregs) fregs = (uint16_t)alen;
            if (__builtin_expect(nxt >= vm->frames_end || (size_t)(vm->reg_stack_end - new_regs) < (size_t)fregs, 0)) return 0;
            if (alen > 0u) {
                if (__builtin_expect(st_off == 0u, 0)) return 0;
                const uint8_t *st = cage + st_off;
                uint32_t slen; memcpy(&slen, st + 8, 4);
                uint16_t ek = (uint16_t)(ameta >> 16);
                if (__builtin_expect(ek == 1u && alen <= slen, 1)) {
                    const uint32_t *sp = (const uint32_t *)(st + 16);
                    for (uint32_t _i = 0u; _i < alen; _i++) {
                        uint32_t sv = sp[_i];
                        if (__builtin_expect(sv == SV_EMPTY, 0)) return 0;
                        new_regs[_i] = unpack_sv(cage, sv);
                    }
                } else if (ek == 0u && alen <= slen) {
                    const double *dp = (const double *)(st + 16);
                    for (uint32_t _i = 0u; _i < alen; _i++) new_regs[_i] = f64_to_u64(dp[_i]);
                } else if (ek == 2u) {
                    const uint32_t *sp = (const uint32_t *)(st + 16);
                    for (uint32_t _i = 0u; _i < alen; _i++) {
                        uint32_t sv = (_i < slen) ? sp[_i] : SV_EMPTY;
                        if (sv == SV_EMPTY) {
                            if (vm->array_push_clean_epoch != vm->proto_epoch) return 0;
                            new_regs[_i] = ETAG_UNDEFINED;
                        } else {
                            new_regs[_i] = unpack_sv(cage, sv);
                        }
                    }
                } else {
                    return 0;
                }
            }
            new_argc = alen;
        } else if ((ameta & 0xffu) == CELL_OBJECT && (ameta & FLAG_OBJ_NON_CONFIG) != 0u) {
            uint32_t aicap = ameta >> 16;
            if (alen == 0u || aicap < 4u || aicap > 20u || vm->args_shapes[aicap - 4u] != alen) return 0;
            uint32_t ak_found = aicap - 4u;
            const uint32_t *sp = (const uint32_t *)(arr + 16);
            if (sp[ak_found] != ((ak_found << 3) | STAG_SMI)) return 0;
            if (ak_found > (uint32_t)nregs) fregs = (uint16_t)ak_found;
            if (nxt >= vm->frames_end || (size_t)(vm->reg_stack_end - new_regs) < (size_t)fregs) return 0;
            for (uint32_t _i = 0u; _i < ak_found; _i++) new_regs[_i] = unpack_sv(cage, sp[_i]);
            new_argc = ak_found;
        } else {
            return 0;
        }
    } else {
        if (__builtin_expect(nxt >= vm->frames_end || (size_t)(vm->reg_stack_end - new_regs) < (size_t)nregs, 0)) return 0;
    }
    if (new_argc < nregs) fill_undef_regs(new_regs, new_argc, nregs);
    nxt->saved_ip = ret_ip; nxt->saved_regs = regs; nxt->saved_ics = ics;
    nxt->regs = new_regs; nxt->closure = target; nxt->this_val = new_this;
    uint64_t fmeta = (uint64_t)fn_id | ((uint64_t)fregs << 32) | ((uint64_t)dst << 48);
    memcpy(&nxt->fn_id, &fmeta, 8); nxt->argc = new_argc; nxt->mod_id = tmod;
    *out_nxt = nxt; *out_code = fm->code;
    return 1;
}

/* Lean 6-arg fast-path lookup for `Map.get(211)` / `Map.has(213)` / `Set.has(222)`.
 * Passing `(bid << 16) | slow_argc` packs 7 logical args into 6 register args so
 * `ibex_try_call_native_fast` emits a zero-frame tail-call `jmp` (zero stack arg)! */
int ibex_try_coll_lookup_fast(
    VmState *vm,
    uint8_t *cage,
    uint64_t slow_this,
    const uint64_t *slow_args,
    uint32_t bid_argc,
    uint64_t *out_res
) {
    uint32_t bid = bid_argc >> 16;
    uint32_t slow_argc = bid_argc & 0xffffu;
    if (__builtin_expect(slow_argc == 0u || (slow_this & PTAG_MASK) != PTAG_OBJECT, 0)) return 0;
    uint64_t kv = slow_args[0];
    if (__builtin_expect((kv & PTAG_MASK) == PTAG_OBJECT, 0)) {
        return ibex_try_call_coll_obj_fast(vm, cage, bid, slow_this, slow_args, slow_argc, out_res);
    }
    const uint8_t *col = cage + (uint32_t)slow_this;
    uint64_t chdr; memcpy(&chdr, col, 8);
    uint32_t cmeta = (uint32_t)chdr;
    uint32_t expected_kind = (bid == BID_SET_HAS) ? CELL_SET : CELL_MAP;
    if (__builtin_expect((cmeta & 0xffu) != expected_kind || (cmeta >> 16) != 0u, 0)) return 0;
    uint32_t clive = (uint32_t)(chdr >> 32);
    if (clive == 0u) {
        *out_res = (bid == BID_MAP_GET) ? ETAG_UNDEFINED : ETAG_FALSE;
        return 1;
    }
    uint32_t ent_off, ht_off, cpad;
    memcpy(&ent_off, col + OFF_COLL_ENTRIES, 4);
    memcpy(&ht_off, col + OFF_COLL_HT, 4);
    memcpy(&cpad, col + OFF_COLL_PAD, 4);
    if (__builtin_expect((cpad != 0u && cpad != vm->obj_hash_epoch) || ent_off == 0u, 0)) return 0;
    const uint8_t *ent = cage + ent_off;
    uint32_t ecap, elen; memcpy(&ecap, ent + OFF_HDR_EXTRA, 4); memcpy(&elen, ent + OFF_SVA_LEN, 4);
    if (__builtin_expect(elen > ecap, 0)) return 0;
    const uint32_t *eslots = (const uint32_t *)(ent + OFF_SVA_SLOTS);
    uint32_t stride = (bid == BID_SET_HAS) ? 1u : 2u;
    if (__builtin_expect((kv & PTAG_MASK) == PTAG_STRING, 1)) {
        uint32_t koff = (uint32_t)kv;
        uint8_t *ks = cage + koff;
        uint32_t kmeta; memcpy(&kmeta, ks, 4);
        const uint8_t *kd; uint32_t klen, kb;
        if (__builtin_expect((kmeta & FLAG_TWO_BYTE) != 0u || !str_raw_view(vm, cage, ks, kmeta, &kd, &klen, &kb) || klen > 1024u, 0)) return 0;
        if (ht_off != 0u) {
            uint32_t khash; memcpy(&khash, ks + OFF_STR_INLINE_HASH, 4);
            if (__builtin_expect(khash == 0u, 0)) {
                uint32_t h = 0x811c9dc5u;
                for (uint32_t _i = 0u; _i < klen; _i++) { h ^= (uint32_t)kd[_i]; h *= 0x01000193u; }
                khash = h;
                if ((kmeta & 0xffu) == CELL_STRING_INLINE && (kmeta & FLAG_COW) == 0u && koff >= vm->nursery_start) {
                    memcpy(ks + OFF_STR_INLINE_HASH, &khash, 4);
                }
            }
            const uint8_t *ht = cage + ht_off;
            uint32_t ht_cap, hcap; memcpy(&ht_cap, ht + OFF_HDR_EXTRA, 4); memcpy(&hcap, ht + OFF_SVA_LEN, 4);
            if (__builtin_expect(hcap > 0u && (hcap & (hcap - 1u)) == 0u && hcap <= ht_cap, 1)) {
                const uint32_t *buckets = (const uint32_t *)(ht + OFF_SVA_SLOTS);
                uint32_t mask = hcap - 1u, pos = khash & mask;
                int fallback = 0;
                for (uint32_t _p = 0u; _p < hcap; _p++) {
                    uint32_t b = buckets[pos];
                    if (b == SV_EMPTY) {
                        *out_res = (bid == BID_MAP_GET) ? ETAG_UNDEFINED : ETAG_FALSE;
                        return 1;
                    }
                    if (b != 0xfffffffcu) {
                        uint32_t eidx = (uint32_t)((int32_t)b >> 3);
                        uint32_t e_ok = (bid == BID_MAP_GET) ? (eidx + 1u < elen) : (eidx < elen);
                        if (e_ok) {
                            int eq = str_key_eq_1b(vm, cage, eslots[eidx], koff, kd, klen, &fallback);
                            if (fallback) break;
                            if (eq) {
                                *out_res = (bid == BID_MAP_GET) ? unpack_sv(cage, eslots[eidx + 1u]) : ETAG_TRUE;
                                return 1;
                            }
                        }
                    }
                    pos = (pos + 1u) & mask;
                }
                if (!fallback) {
                    *out_res = (bid == BID_MAP_GET) ? ETAG_UNDEFINED : ETAG_FALSE;
                    return 1;
                }
            }
        } else if (elen <= 16u) {
            int fallback = 0;
            for (uint32_t _i = 0u; _i + stride <= elen; _i += stride) {
                int eq = str_key_eq_1b(vm, cage, eslots[_i], koff, kd, klen, &fallback);
                if (fallback) break;
                if (eq) {
                    *out_res = (bid == BID_MAP_GET) ? unpack_sv(cage, eslots[_i + 1u]) : ETAG_TRUE;
                    return 1;
                }
            }
            if (!fallback) {
                *out_res = (bid == BID_MAP_GET) ? ETAG_UNDEFINED : ETAG_FALSE;
                return 1;
            }
        }
        return 0;
    }
    if (kv < FIRST_TAG_BITS) {
        double kd = u64_to_f64(kv);
        int k_nan = (kd != kd);
        if (ht_off != 0u) {
            uint64_t bits = (kd == 0.0) ? 0ull : (k_nan ? CANONICAL_NAN_BITS : kv);
            uint32_t kh = (uint32_t)(bits ^ (bits >> 32));
            kh ^= kh >> 16; kh *= 0x7feb352du; kh ^= kh >> 15; kh *= 0x846ca68bu; kh ^= kh >> 16;
            const uint8_t *ht = cage + ht_off;
            uint32_t ht_cap, hcap; memcpy(&ht_cap, ht + OFF_HDR_EXTRA, 4); memcpy(&hcap, ht + OFF_SVA_LEN, 4);
            if (__builtin_expect(hcap > 0u && (hcap & (hcap - 1u)) == 0u && hcap <= ht_cap, 1)) {
                const uint32_t *buckets = (const uint32_t *)(ht + OFF_SVA_SLOTS);
                uint32_t mask = hcap - 1u, pos = kh & mask;
                for (uint32_t _p = 0u; _p < hcap; _p++) {
                    uint32_t b = buckets[pos];
                    if (b == SV_EMPTY) {
                        *out_res = (bid == BID_MAP_GET) ? ETAG_UNDEFINED : ETAG_FALSE;
                        return 1;
                    }
                    if (b != 0xfffffffcu) {
                        uint32_t eidx = (uint32_t)((int32_t)b >> 3);
                        uint32_t e_ok = (bid == BID_MAP_GET) ? (eidx + 1u < elen) : (eidx < elen);
                        if (e_ok) {
                            uint32_t sv_k = eslots[eidx];
                            if (sv_k != SV_EMPTY) {
                                uint64_t ev = unpack_sv(cage, sv_k);
                                if (ev < FIRST_TAG_BITS) {
                                    double ed = u64_to_f64(ev);
                                    if (k_nan ? (ed != ed) : (ed == kd)) {
                                        *out_res = (bid == BID_MAP_GET) ? unpack_sv(cage, eslots[eidx + 1u]) : ETAG_TRUE;
                                        return 1;
                                    }
                                }
                            }
                        }
                    }
                    pos = (pos + 1u) & mask;
                }
                *out_res = (bid == BID_MAP_GET) ? ETAG_UNDEFINED : ETAG_FALSE;
                return 1;
            }
        } else if (elen <= 16u) {
            for (uint32_t _i = 0u; _i + stride <= elen; _i += stride) {
                uint32_t sv_k = eslots[_i];
                if (sv_k != SV_EMPTY) {
                    uint64_t ev = unpack_sv(cage, sv_k);
                    if (ev < FIRST_TAG_BITS) {
                        double ed = u64_to_f64(ev);
                        if (k_nan ? (ed != ed) : (ed == kd)) {
                            *out_res = (bid == BID_MAP_GET) ? unpack_sv(cage, eslots[_i + 1u]) : ETAG_TRUE;
                            return 1;
                        }
                    }
                }
            }
            *out_res = (bid == BID_MAP_GET) ? ETAG_UNDEFINED : ETAG_FALSE;
            return 1;
        }
    }
    return 0;
}

/* Lean 6-arg tail-callable fast path for `Object.prototype.hasOwnProperty(20)` / `Object.hasOwn(19)`. */
int ibex_try_has_own_fast(
    VmState *vm,
    uint8_t *cage,
    uint64_t slow_this,
    const uint64_t *slow_args,
    uint32_t bid_argc,
    uint64_t *out_res
) {
    uint32_t bid = bid_argc >> 16;
    uint32_t slow_argc = bid_argc & 0xffffu;
    uint64_t ov, kv;
    if (bid == BID_OBJECT_PROTO_HAS_OWN) {
        if (__builtin_expect(slow_argc == 0u, 0)) return 0;
        ov = slow_this; kv = slow_args[0];
    } else {
        if (__builtin_expect(slow_argc < 2u, 0)) return 0;
        ov = slow_args[0]; kv = slow_args[1];
    }
    if (__builtin_expect((ov & PTAG_MASK) != PTAG_OBJECT || (kv & PTAG_MASK) != PTAG_STRING, 0)) return 0;
    const uint8_t *o = cage + (uint32_t)ov;
    uint64_t ohdr; memcpy(&ohdr, o, 8);
    uint32_t okind = (uint32_t)ohdr & 0xffu;
    if (__builtin_expect(okind == CELL_OBJECT, 1)) {
        uint32_t sh = (uint32_t)(ohdr >> 32), kp = (uint32_t)kv;
        if (sh == vm->empty_shape_id) { *out_res = ETAG_FALSE; return 1; }
        const ByValEntry *be = inline_by_val_lookup_2way(vm, cage, vm->by_val_get, sh, kp);
        if (__builtin_expect(be != NULL, 1)) {
            uint32_t bk = be->slot_kind >> 24;
            if (bk == PIC_OWN_INLINE || bk == PIC_OWN_GETTER) {
                *out_res = ETAG_TRUE;
                return 1;
            }
            if ((bk == PIC_ABSENT && be->new_shape_id == 0u)
                || bk == PIC_PROTO_INLINE || bk == PIC_PROTO_OVERFLOW || bk == PIC_PROTO_GETTER) {
                *out_res = ETAG_FALSE;
                return 1;
            }
        }
        return 0;
    }
    if (okind == CELL_ARRAY && (((uint32_t)ohdr) & FLAG_ARRAY_HAS_INDEX_PROPS) == 0u) {
        uint32_t idx;
        if (parse_ascii_arr_idx(vm, cage, kv, &idx)) {
            uint32_t alen = (uint32_t)(ohdr >> 32);
            if (idx >= alen) { *out_res = ETAG_FALSE; return 1; }
            uint32_t st_off; memcpy(&st_off, o + 12, 4);
            if (st_off == 0u) { *out_res = ETAG_FALSE; return 1; }
            uint32_t st_len; memcpy(&st_len, cage + st_off + 8, 4);
            if (idx >= st_len) { *out_res = ETAG_FALSE; return 1; }
            if ((((uint32_t)ohdr) >> 16) == 0u) { *out_res = ETAG_TRUE; return 1; }
            uint32_t sv; memcpy(&sv, cage + st_off + 16 + (size_t)idx * 4u, 4);
            *out_res = (sv != SV_EMPTY) ? ETAG_TRUE : ETAG_FALSE;
            return 1;
        }
        const uint8_t *sc = cage + (uint32_t)kv; uint32_t sm; memcpy(&sm, sc, 4);
        const uint8_t *sd; uint32_t sl, sb;
        if ((sm & FLAG_TWO_BYTE) == 0u && str_raw_view(vm, cage, sc, sm, &sd, &sl, &sb) && sl == 6u && memcmp(sd, "length", 6) == 0) {
            *out_res = ETAG_TRUE; return 1;
        }
    }
    return 0;
}

/* Lean 6-arg tail-callable fast path for `String.prototype.startsWith(66)` / `endsWith(67)`
 * supporting both 1-arg and 2-arg `pos`/`endPos` (eliminates Prettier's 64 `startsWith(t, e)` slow calls!). */
int ibex_try_str_starts_ends_with_fast(
    VmState *vm,
    uint8_t *cage,
    uint64_t slow_this,
    const uint64_t *slow_args,
    uint32_t bid_argc,
    uint64_t *out_res
) {
    uint32_t bid = bid_argc >> 16;
    uint32_t slow_argc = bid_argc & 0xffffu;
    if (__builtin_expect((slow_argc != 1u && slow_argc != 2u)
        || (slow_this & PTAG_MASK) != PTAG_STRING
        || (slow_args[0] & PTAG_MASK) != PTAG_STRING, 0)) return 0;
    const uint8_t *sa = cage + (uint32_t)slow_this;
    const uint8_t *sb = cage + (uint32_t)slow_args[0];
    uint32_t ma, mb; memcpy(&ma, sa, 4); memcpy(&mb, sb, 4);
    const uint8_t *da, *db; uint32_t la, lb, ba, bb;
    if (__builtin_expect(((ma | mb) & FLAG_TWO_BYTE) != 0u
        || !str_raw_view(vm, cage, sa, ma, &da, &la, &ba)
        || !str_raw_view(vm, cage, sb, mb, &db, &lb, &bb)
        || lb > 4096u, 0)) return 0;
    if (bid == BID_STRING_STARTS_WITH) {
        uint32_t pos = 0u;
        if (slow_argc == 2u && slow_args[1] != ETAG_UNDEFINED) {
            if (__builtin_expect(slow_args[1] >= FIRST_TAG_BITS, 0)) return 0;
            double d = u64_to_f64(slow_args[1]);
            if (d != d || d <= 0.0) pos = 0u;
            else if (d >= (double)la) pos = la;
            else if (d <= 2147483647.0) pos = (uint32_t)(int32_t)d;
            else return 0;
        }
        uint32_t ok = (lb <= la - pos) && (lb == 0u || memcmp(da + pos, db, lb) == 0);
        *out_res = ETAG_BOOL | (uint64_t)ok;
        return 1;
    }
    uint32_t end = la;
    if (slow_argc == 2u && slow_args[1] != ETAG_UNDEFINED) {
        if (__builtin_expect(slow_args[1] >= FIRST_TAG_BITS, 0)) return 0;
        double d = u64_to_f64(slow_args[1]);
        if (d != d || d <= 0.0) end = 0u;
        else if (d >= (double)la) end = la;
        else if (d <= 2147483647.0) end = (uint32_t)(int32_t)d;
        else return 0;
    }
    uint32_t ok = (lb <= end) && (lb == 0u || memcmp(da + (end - lb), db, lb) == 0);
    *out_res = ETAG_BOOL | (uint64_t)ok;
    return 1;
}

