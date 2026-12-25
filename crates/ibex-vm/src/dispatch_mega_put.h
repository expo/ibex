/* Keyed and polymorphic property stores through the shared `mega_put` cache.
 * @ref LLP 0007.017#23-dict-shape-getbyidputbyid-numeric-objnum-by_val--symbol-op_put_by_val-shapers-slowrs-pic_cachers-dispatch_objincc-dispatchc-emit_icrs — readers of the pairs that record_mega_put_key fills
 */
#ifndef IBEX_DISPATCH_MEGA_PUT_H
#define IBEX_DISPATCH_MEGA_PUT_H

#include "dispatch_fast_inline.h"

static inline const MegaGetEntry *mega_put_find(const VmState *vm, uint32_t sh, uint32_t mkey) {
    uint32_t h = (sh * 2654435761u) ^ (mkey * 40503u);
    h = (h ^ (h >> 16)) & 1023u;
    const MegaGetEntry *mp = &vm->mega_put[h];
    if (__builtin_expect(mp->shape_id == sh && mp->mod_key == mkey, 1)) return mp;
    mp = &vm->mega_put[h ^ 1u];
    return mp->shape_id == sh && mp->mod_key == mkey ? mp : NULL;
}

static inline int inline_mega_put_key(
    VmState *vm,
    uint8_t *cage,
    uint32_t obj_off,
    uint8_t *obj,
    uint32_t meta,
    uint32_t sh,
    uint32_t mkey,
    uint64_t vv
) {
    const MegaGetEntry *mp = mega_put_find(vm, sh, mkey);
    if (__builtin_expect(mp == NULL, 0)) return 0;
    uint32_t kind = mp->kind_epoch & 0xffu, sl = mp->slot, icap = meta >> 16, sv;
    if (kind == PIC_OWN_INLINE || kind == PIC_OWN_OVERFLOW) {
        uint32_t rsl = (kind == PIC_OWN_INLINE) ? sl : (mp->aux_u32 + sl);
        if (!try_pack_sv_fast(vm, cage, vv, &sv)) return 0;
        if (rsl < icap) {
            memcpy(obj + 16 + (size_t)rsl * 4u, &sv, 4);
            check_write_barrier(vm, cage, obj_off, sv);
            return 1;
        }
        uint32_t ov_off; memcpy(&ov_off, obj + 8, 4);
        if (ov_off != 0u) {
            uint32_t ov_len; memcpy(&ov_len, cage + ov_off + 8, 4);
            if ((rsl - icap) < ov_len) {
                memcpy(cage + ov_off + 16 + (size_t)(rsl - icap) * 4u, &sv, 4);
                check_write_barrier(vm, cage, ov_off, sv);
                return 1;
            }
        }
    } else if (kind == PIC_ADD_INLINE && sl < icap
        && (mp->kind_epoch >> 8) == (vm->proto_epoch & 0x00ffffffu)) {
        if (!try_pack_sv_fast(vm, cage, vv, &sv)) return 0;
        uint32_t nsh = mp->aux_u32;
        memcpy(obj + 16 + (size_t)sl * 4u, &sv, 4);
        memcpy(obj + 4, &nsh, 4);
        check_write_barrier(vm, cage, obj_off, sv);
        return 1;
    } else if (kind == PIC_ADD_OVERFLOW
        && (mp->kind_epoch >> 8) == (vm->proto_epoch & 0x00ffffffu)) {
        return ibex_try_put_add_overflow(vm, cage, obj_off, obj, icap, sl, mp->aux_u32, vv);
    }
    return 0;
}

#endif
