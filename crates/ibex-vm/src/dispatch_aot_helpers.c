/*
 * Shared module-independent AOT compact IC / call / construct / OOL value helpers.
 * Compiled once into `libibex_dispatch.a` / `libibex_aot_rt.a` with `-ffunction-sections`
 * so per-module AOT `.c` files do not re-emit ~420 lines of identical runtime helpers
 * and `ld -dead_strip` drops unused helpers in `--aot-size` binaries.
 *
 * @ref LLP 0024.003#21-move-module-independent-aot-compactcold-helpers-into-libibex_aot_rta-cratesibex-vmsrcdispatch_aot_helpersc-dispatch_abih-cratesibex-aotsrcemit_icrs-librs — shared AOT runtime helpers
 */
#include "dispatch_abi.h"
#include "dispatch_fast_inline.h"
#include <string.h>

int ibex_aot_ool_try_pack_sv(VmState *vm, uint8_t *cage, uint64_t v, uint32_t *out_sv) {
    return try_pack_sv_fast(vm, cage, v, out_sv);
}

uint32_t ibex_aot_ool_truthy(VmState *vm, const uint8_t *cage, uint64_t v) {
    return inline_truthy(vm, cage, v);
}

void ibex_aot_ool_wb(VmState *vm, uint8_t *cage, uint32_t off, uint32_t sv) {
    check_write_barrier(vm, cage, off, sv);
}

void ibex_aot_ool_store_cell(VmState *vm, uint8_t *cage, uint64_t cell, uint32_t sv) {
    uint32_t off = (uint32_t)cell;
    memcpy(cage + off + OFF_UPVAL_VALUE, &sv, 4);
    check_write_barrier(vm, cage, off, sv);
}

void ibex_aot_ool_set_cl_upval(VmState *vm, uint8_t *cage, uint64_t cl, uint32_t idx, uint32_t sv) {
    uint32_t off = (uint32_t)cl;
    memcpy(cage + off + OFF_CL_UPVALS + (size_t)idx * 4u, &sv, 4);
    check_write_barrier(vm, cage, off, sv);
}

static __attribute__((always_inline)) inline void aot_fill_undef_fast(uint64_t *dst, uint32_t from, uint32_t to) {
    if (from >= to) return;
    uint32_t n = to - from;
    uint64_t *p = dst + from;
    uint64_t u = ETAG_UNDEFINED;
    while (n >= 8u) {
        p[0] = u; p[1] = u; p[2] = u; p[3] = u;
        p[4] = u; p[5] = u; p[6] = u; p[7] = u;
        p += 8;
        n -= 8u;
        /* Prevent Clang LoopIdiomRecognize from lowering short fills into _platform_memset_pattern16 PLT calls. */
        __asm__ volatile("" : "+r"(p) : : "memory");
    }
    switch (n) {
        case 7: p[6] = u; IBEX_FALLTHROUGH;
        case 6: p[5] = u; IBEX_FALLTHROUGH;
        case 5: p[4] = u; IBEX_FALLTHROUGH;
        case 4: p[3] = u; IBEX_FALLTHROUGH;
        case 3: p[2] = u; IBEX_FALLTHROUGH;
        case 2: p[1] = u; IBEX_FALLTHROUGH;
        case 1: p[0] = u; IBEX_FALLTHROUGH;
        default: break;
    }
}

int ibex_aot_try_mega_get_key(
    const VmState *vm,
    const uint8_t *cage,
    const uint8_t *o,
    uint32_t sh,
    uint32_t ic,
    uint32_t mkey,
    uint64_t *out_val
) {
    uint32_t base = ((sh * 2654435761u) ^ (mkey * 40503u)) & 4094u;
    const MegaGetEntry *me = &vm->mega_get[base];
    if (__builtin_expect(me->shape_id != sh || me->mod_key != mkey, 0)) {
        me = &vm->mega_get[base + 1u];
        if (__builtin_expect(me->shape_id != sh || me->mod_key != mkey, 0)) return 0;
    }
    uint32_t ke = me->kind_epoch, kd = ke & 0xffu, sl = me->slot;
    if (__builtin_expect(kd == PIC_OWN_INLINE || kd == PIC_OWN_OVERFLOW, 1)) {
        uint32_t rsl = (kd == PIC_OWN_INLINE) ? sl : (me->aux_u32 + sl);
        return inline_read_own_slot(cage, o, ic, rsl, out_val);
    } else if (kd == PIC_PROTO_INLINE && (ke >> 8) == (vm->proto_epoch & 0x00ffffffu)) {
        uint32_t sv;
        memcpy(&sv, cage + me->aux_u32 + 16 + (size_t)sl * 4u, 4);
        *out_val = unpack_sv(cage, sv);
        return 1;
    } else if (kd == PIC_PROTO_OVERFLOW && (ke >> 8) == (vm->proto_epoch & 0x00ffffffu)) {
        uint32_t ov, ovl, sv;
        memcpy(&ov, cage + me->aux_u32 + 8, 4);
        if (ov != 0u) {
            memcpy(&ovl, cage + ov + 8, 4);
            if (sl < ovl) {
                memcpy(&sv, cage + ov + 16 + (size_t)sl * 4u, 4);
                *out_val = unpack_sv(cage, sv);
                return 1;
            }
        }
    } else if (kd == PIC_ABSENT && (ke >> 8) == (vm->proto_epoch & 0x00ffffffu)) {
        *out_val = ETAG_UNDEFINED;
        return 1;
    } else if (kd == PIC_OWN_GETTER || (kd == PIC_PROTO_GETTER && (ke >> 8) == (vm->proto_epoch & 0x00ffffffu))) {
        const uint8_t *h = (kd == PIC_OWN_GETTER) ? o : (cage + me->aux_u32);
        uint32_t hm, acc_sv;
        memcpy(&hm, h, 4);
        uint32_t hic = hm >> 16;
        if (sl < hic) {
            memcpy(&acc_sv, h + 16 + (size_t)sl * 4u, 4);
        } else {
            uint32_t ov, ovl;
            memcpy(&ov, h + 8, 4);
            if (ov == 0u) return 0;
            memcpy(&ovl, cage + ov + 8, 4);
            if (sl - hic >= ovl) return 0;
            memcpy(&acc_sv, cage + ov + 16 + (size_t)(sl - hic) * 4u, 4);
        }
        if ((acc_sv & STAG_MASK) == STAG_CELL) {
            uint32_t gsv;
            memcpy(&gsv, cage + (acc_sv & ~7u) + 16, 4);
            if (gsv == SV_UNDEFINED) { *out_val = ETAG_UNDEFINED; return 1; }
            if ((gsv & STAG_MASK) == STAG_OBJECT) { *out_val = PTAG_OBJECT | (uint64_t)(gsv & ~7u); return 2; }
        }
    }
    return 0;
}

static inline int aot_try_mega_get(
    const VmState *vm,
    const uint8_t *cage,
    const uint8_t *o,
    uint32_t sh,
    uint32_t ic,
    uint16_t atom_id,
    uint64_t *out_val
) {
    return ibex_aot_try_mega_get_key(vm, cage, o, sh, ic, (vm->cur_module_id << 16) | (uint32_t)atom_id, out_val);
}

int ibex_aot_cold_pic_get_extra(
    const VmState *vm,
    const uint8_t *cage,
    const uint8_t *o,
    uint32_t sh,
    uint32_t ic,
    uint16_t atom_id,
    const Pic4 *pic,
    uint64_t *out_val
) {
    for (int k = 0; k < 4; k++) {
        if (pic->entries[k].shape_id == sh) {
            uint32_t ke = pic->entries[k].kind_epoch, kd = ke & 0xffu, sl = pic->entries[k].slot;
            if (kd == PIC_OWN_INLINE || kd == PIC_OWN_OVERFLOW) {
                uint32_t rsl = (kd == PIC_OWN_INLINE) ? sl : (pic->entries[k].aux_u32 + sl);
                return inline_read_own_slot(cage, o, ic, rsl, out_val);
            } else if (kd == PIC_PROTO_INLINE && (ke >> 8) == (vm->proto_epoch & 0x00ffffffu)) {
                uint32_t sv;
                memcpy(&sv, cage + pic->entries[k].aux_u32 + 16 + (size_t)sl * 4u, 4);
                *out_val = unpack_sv(cage, sv);
                return 1;
            } else if (kd == PIC_PROTO_OVERFLOW && (ke >> 8) == (vm->proto_epoch & 0x00ffffffu)) {
                uint32_t ov, ovl, sv;
                memcpy(&ov, cage + pic->entries[k].aux_u32 + 8, 4);
                if (ov != 0u) {
                    memcpy(&ovl, cage + ov + 8, 4);
                    if (sl < ovl) {
                        memcpy(&sv, cage + ov + 16 + (size_t)sl * 4u, 4);
                        *out_val = unpack_sv(cage, sv);
                        return 1;
                    }
                }
            } else if (kd == PIC_ABSENT && (ke >> 8) == (vm->proto_epoch & 0x00ffffffu)) {
                *out_val = ETAG_UNDEFINED;
                return 1;
            } else if (kd == PIC_OWN_GETTER || (kd == PIC_PROTO_GETTER && (ke >> 8) == (vm->proto_epoch & 0x00ffffffu))) {
                const uint8_t *h = (kd == PIC_OWN_GETTER) ? o : (cage + pic->entries[k].aux_u32);
                uint32_t hm, acc_sv;
                memcpy(&hm, h, 4);
                uint32_t hic = hm >> 16;
                if (sl < hic) {
                    memcpy(&acc_sv, h + 16 + (size_t)sl * 4u, 4);
                } else {
                    uint32_t ov, ovl;
                    memcpy(&ov, h + 8, 4);
                    if (ov == 0u) return 0;
                    memcpy(&ovl, cage + ov + 8, 4);
                    if (sl - hic >= ovl) return 0;
                    memcpy(&acc_sv, cage + ov + 16 + (size_t)(sl - hic) * 4u, 4);
                }
                if ((acc_sv & STAG_MASK) == STAG_CELL) {
                    uint32_t gsv;
                    memcpy(&gsv, cage + (acc_sv & ~7u) + 16, 4);
                    if (gsv == SV_UNDEFINED) { *out_val = ETAG_UNDEFINED; return 1; }
                    if ((gsv & STAG_MASK) == STAG_OBJECT) { *out_val = PTAG_OBJECT | (uint64_t)(gsv & ~7u); return 2; }
                }
            } else if (kd == PIC_DATAVIEW_BYTE_LEN && (ke >> 8) == (vm->proto_epoch & 0x00ffffffu)) {
                if (ic >= 3u) {
                    uint32_t sv0, sv2;
                    memcpy(&sv0, o + 16, 4);
                    memcpy(&sv2, o + 24, 4);
                    if ((sv0 & STAG_MASK) == STAG_OBJECT) {
                        const uint8_t *ab = cage + (sv0 & ~7u);
                        uint32_t abm, abh;
                        memcpy(&abm, ab, 4);
                        memcpy(&abh, ab + 16, 4);
                        const uint8_t *_ep;
                        uint32_t _el;
                        if ((abm & 0xffu) == CELL_ARRAY_BUFFER && (abm & FLAG_AB_RESIZABLE) == 0u
                            && ept_resolve_buffer_ro(vm, abh, &_ep, &_el)) {
                            *out_val = unpack_sv(cage, sv2);
                            return 1;
                        }
                    }
                }
            }
            return 0;
        }
    }
    return aot_try_mega_get(vm, cage, o, sh, ic, atom_id, out_val);
}

int ibex_aot_cold_pic_put_poly(
    VmState *vm,
    uint8_t *cage,
    uint32_t off,
    uint32_t sh,
    uint32_t ic,
    uint32_t atom_id,
    const Pic4 *pic,
    uint64_t val
) {
    uint32_t ke = 0u, kd = 0u, sl = 0u, aux = 0u;
    int found = 0;
    for (int k = 0; k < 4; k++) {
        if (pic->entries[k].shape_id == sh) {
            ke = pic->entries[k].kind_epoch;
            kd = ke & 0xffu;
            sl = pic->entries[k].slot;
            aux = pic->entries[k].aux_u32;
            found = 1;
            break;
        }
    }
    if (!found && pic->entries[3].shape_id != 0u) {
        uint32_t mkey = (vm->cur_module_id << 16) | atom_id;
        const MegaGetEntry *mp = &vm->mega_put[((sh * 2654435761u) ^ (mkey * 40503u)) & 1023u];
        if (mp->shape_id == sh && mp->mod_key == mkey) {
            ke = mp->kind_epoch;
            kd = ke & 0xffu;
            sl = mp->slot;
            aux = mp->aux_u32;
            found = 1;
        }
    }
    if (!found) return 0;
    if (kd == PIC_OWN_INLINE || kd == PIC_OWN_OVERFLOW) {
        uint32_t rsl = (kd == PIC_OWN_INLINE) ? sl : (aux + sl), sv;
        if (!try_pack_sv_fast(vm, cage, val, &sv)) return 0;
        if (rsl < ic) {
            memcpy(cage + off + 16 + (size_t)rsl * 4u, &sv, 4);
            check_write_barrier(vm, cage, off, sv);
            return 1;
        }
        uint32_t ovf;
        memcpy(&ovf, cage + off + 8, 4);
        if (ovf != 0u) {
            uint32_t ovl;
            memcpy(&ovl, cage + ovf + 8, 4);
            if ((rsl - ic) < ovl) {
                memcpy(cage + ovf + 16 + (size_t)(rsl - ic) * 4u, &sv, 4);
                check_write_barrier(vm, cage, ovf, sv);
                return 1;
            }
        }
    } else if (kd == PIC_ADD_INLINE && (ke >> 8) == (vm->proto_epoch & 0x00ffffffu) && __builtin_expect(sl < ic, 1)) {
        uint32_t sv;
        if (!try_pack_sv_fast(vm, cage, val, &sv)) return 0;
        uint8_t *o2 = cage + off;
        memcpy(o2 + 16 + (size_t)sl * 4u, &sv, 4);
        memcpy(o2 + 4, &aux, 4);
        check_write_barrier(vm, cage, off, sv);
        return 1;
    } else if (kd == PIC_ADD_OVERFLOW && (ke >> 8) == (vm->proto_epoch & 0x00ffffffu)) {
        return ibex_try_put_add_overflow(vm, cage, off, cage + off, ic, sl, aux, val);
    }
    return 0;
}

int ibex_aot_pic_get_synth_cell(
    const VmState *vm,
    const uint8_t *cage,
    const uint8_t *o,
    uint64_t ohdr,
    const Pic4 *pic,
    uint64_t *out_val
) {
    uint32_t meta = (uint32_t)ohdr, kind = meta & 0xffu, synth = 0u;
    if (kind == CELL_ARRAY) {
        uint32_t proto, props;
        memcpy(&proto, o + 8, 4);
        memcpy(&props, o + 16, 4);
        if (props != 0u) {
            if (inline_pic_get_own_props(cage, props, pic, out_val)) return 1;
            if (proto == vm->array_proto) {
                uint32_t psh;
                memcpy(&psh, cage + props + 4, 4);
                if (psh < 0x80000000u) synth = psh | 0x80000000u;
            }
        } else if (proto == vm->array_proto) synth = SYNTH_SHAPE_ARRAY;
    } else if (kind == CELL_MAP) {
        uint32_t proto, props;
        memcpy(&proto, o + 8, 4);
        memcpy(&props, o + 16, 4);
        if (props == 0u && proto == vm->map_proto) synth = SYNTH_SHAPE_MAP;
    } else if (kind == CELL_SET) {
        uint32_t proto, props;
        memcpy(&proto, o + 8, 4);
        memcpy(&props, o + 16, 4);
        if (props == 0u && proto == vm->set_proto) synth = SYNTH_SHAPE_SET;
    } else if (kind == CELL_REGEXP) {
        uint32_t proto, props;
        memcpy(&proto, o + 8, 4);
        memcpy(&props, o + 24, 4);
        if (props == 0u && proto == vm->regexp_proto) synth = SYNTH_SHAPE_REGEXP;
    } else if (kind == CELL_PROMISE) {
        uint32_t proto, props;
        memcpy(&proto, o + 8, 4);
        memcpy(&props, o + 20, 4);
        if (props == 0u && proto == vm->promise_proto) synth = SYNTH_SHAPE_PROMISE;
    } else if (kind == CELL_TYPED_ARRAY && (meta & (FLAG_TA_AUTO_LEN | FLAG_TA_CUSTOM_PROTO)) == 0u) {
        uint32_t ab_off, props;
        memcpy(&ab_off, o + 8, 4);
        memcpy(&props, o + 32, 4);
        if (ab_off != 0u && props == 0u) {
            const uint8_t *ab = cage + ab_off;
            uint32_t abm, abh;
            memcpy(&abm, ab, 4);
            memcpy(&abh, ab + 16, 4);
            const uint8_t *_ep;
            uint32_t _el;
            if ((abm & 0xffu) == CELL_ARRAY_BUFFER && (abm & FLAG_AB_RESIZABLE) == 0u
                && ept_resolve_buffer_ro(vm, abh, &_ep, &_el)) synth = SYNTH_SHAPE_TYPED_ARRAY;
        }
    } else if (kind == CELL_ARRAY_BUFFER && (meta & FLAG_AB_SHARED) == 0u) {
        uint32_t proto, props;
        memcpy(&proto, o + 12, 4);
        memcpy(&props, o + 24, 4);
        if (props == 0u && proto == vm->array_buffer_proto) synth = SYNTH_SHAPE_ARRAY_BUFFER;
    } else if (kind == CELL_WEAKMAP) {
        uint32_t proto, props;
        memcpy(&proto, o + 8, 4);
        memcpy(&props, o + 16, 4);
        if (props == 0u && proto == vm->weakmap_proto) synth = SYNTH_SHAPE_WEAKMAP;
    } else if (kind == CELL_NATIVE_FN || kind == CELL_CLOSURE) {
        uint32_t proto, props;
        memcpy(&proto, o + 8, 4);
        memcpy(&props, o + 16, 4);
        if (props != 0u) {
            if (inline_pic_get_own_props(cage, props, pic, out_val)) return 1;
            if (proto == vm->function_proto) {
                uint32_t psh;
                memcpy(&psh, cage + props + 4, 4);
                if (psh < 0x40000000u) synth = psh | 0x40000000u;
            }
        } else if (proto == vm->function_proto) synth = SYNTH_SHAPE_FUNCTION;
    }
    return synth ? inline_pic_get_synth_cell(vm, cage, o, ohdr, synth, pic, out_val) : 0;
}

int ibex_aot_compact_get_by_id(
    const VmState *vm,
    const uint8_t *cage,
    uint64_t ov,
    uint16_t atom_id,
    const Pic4 *pic,
    uint64_t *out_val
) {
    if (__builtin_expect((ov & PTAG_MASK) == PTAG_OBJECT, 1)) {
        const uint8_t *o = cage + (uint32_t)ov;
        uint64_t hdr;
        memcpy(&hdr, o, 8);
        uint32_t kind = (uint32_t)hdr & 0xffu;
        if (__builtin_expect(kind == CELL_OBJECT, 1)) {
            uint32_t sh = (uint32_t)(hdr >> 32), ic = ((uint32_t)hdr) >> 16;
            return ibex_aot_cold_pic_get_extra(vm, cage, o, sh, ic, atom_id, pic, out_val);
        }
        return ibex_aot_pic_get_synth_cell(vm, cage, o, hdr, pic, out_val);
    } else if ((ov & PTAG_MASK) == PTAG_STRING) {
        return inline_pic_get_proto_synth(vm, cage, SYNTH_SHAPE_STRING, pic, out_val);
    } else if (ov < FIRST_TAG_BITS) {
        return inline_pic_get_proto_synth(vm, cage, SYNTH_SHAPE_NUMBER, pic, out_val);
    }
    return 0;
}

int ibex_aot_try_put_arr_len(
    uint8_t *cage,
    uint8_t *o,
    uint64_t hdr,
    const Pic4 *pic,
    uint64_t val
) {
    uint32_t meta = (uint32_t)hdr;
    if ((meta & (FLAG_FROZEN | FLAG_ARRAY_HAS_INDEX_PROPS)) != 0u || (meta >> 16) > 1u || val >= FIRST_TAG_BITS) return 0;
    uint32_t props;
    memcpy(&props, o + 16, 4);
    if (props != 0u || pic->entries[0].shape_id != SYNTH_SHAPE_ARRAY || (pic->entries[0].kind_epoch & 0xffu) != PIC_ARRAY_LEN_PUT) return 0;
    double nd = u64_to_f64(val);
    uint32_t clen = (uint32_t)(hdr >> 32);
    if (nd < 0.0 || nd > (double)clen || (double)(uint32_t)nd != nd) return 0;
    uint32_t nlen = (uint32_t)nd;
    uint32_t st;
    memcpy(&st, o + 12, 4);
    if (st != 0u) {
        uint8_t *stp = cage + st;
        uint32_t sc, sl;
        memcpy(&sc, stp + 4, 4);
        memcpy(&sl, stp + 8, 4);
        if (sl > sc) return 0;
        if (nlen < sl) {
            if ((meta >> 16) != 0u) {
                if (sl - nlen > 64u) return 0;
                uint32_t emp = SV_EMPTY;
                for (uint32_t _i = nlen; _i < sl; _i++) memcpy(stp + 16 + (size_t)_i * 4u, &emp, 4);
            }
            memcpy(stp + 8, &nlen, 4);
        }
    }
    memcpy(o + 4, &nlen, 4);
    return 1;
}

int ibex_aot_compact_put_by_id(
    VmState *vm,
    uint8_t *cage,
    uint64_t ov,
    uint64_t val,
    uint32_t atom_id,
    const Pic4 *pic
) {
    if (__builtin_expect((ov & PTAG_MASK) != PTAG_OBJECT, 0)) return 0;
    uint32_t off = (uint32_t)ov;
    uint8_t *o = cage + off;
    uint64_t hdr;
    memcpy(&hdr, o, 8);
    uint32_t kind = (uint32_t)hdr & 0xffu;
    if (__builtin_expect(kind != CELL_OBJECT, 0)) {
        return (kind == CELL_ARRAY) ? ibex_aot_try_put_arr_len(cage, o, hdr, pic, val) : 0;
    }
    uint32_t sh = (uint32_t)(hdr >> 32), ic = ((uint32_t)hdr) >> 16;
    return ibex_aot_cold_pic_put_poly(vm, cage, off, sh, ic, atom_id, pic, val);
}

int ibex_aot_compact_get_by_val(
    const VmState *vm,
    const uint8_t *cage,
    uint64_t ov,
    uint64_t kv,
    uint64_t *out_val
) {
    if (__builtin_expect(((ov & PTAG_MASK) == PTAG_OBJECT) & (kv < FIRST_TAG_BITS), 1)) {
        const uint8_t *o = cage + (uint32_t)ov;
        uint32_t m;
        memcpy(&m, o, 4);
        uint32_t k = m & 0xffu;
        double kd = u64_to_f64(kv);
        if (kd >= 0.0 && kd <= 2147483647.0) {
            int32_t si = (int32_t)kd;
            if ((double)si == kd) {
                uint32_t idx = (uint32_t)si, len;
                memcpy(&len, o + 4, 4);
                if (k == CELL_ARRAY && idx < len) {
                    uint32_t st;
                    memcpy(&st, o + 12, 4);
                    uint16_t ek = (uint16_t)(m >> 16);
                    if (st != 0u) {
                        if (ek == 0u) {
                            uint32_t dl;
                            memcpy(&dl, cage + st + 8, 4);
                            if (idx < dl) {
                                double dv;
                                memcpy(&dv, cage + st + 16 + (size_t)idx * 8u, 8);
                                *out_val = f64_to_u64(dv);
                                return 1;
                            }
                        } else {
                            uint32_t sl;
                            memcpy(&sl, cage + st + 8, 4);
                            if (idx < sl) {
                                uint32_t sv;
                                memcpy(&sv, cage + st + 16 + (size_t)idx * 4u, 4);
                                if (sv != SV_EMPTY) {
                                    *out_val = unpack_sv(cage, sv);
                                    return 1;
                                }
                            }
                        }
                    }
                } else if (k == CELL_TYPED_ARRAY && idx < len) {
                    if (inline_ta_get(vm, cage, o, m, idx, out_val)) return 1;
                } else if (k == CELL_OBJECT && (m & FLAG_OBJ_NON_CONFIG) != 0u && len != 0u) {
                    uint32_t aic = m >> 16;
                    if (aic >= 5u && aic <= 20u && idx < aic - 4u && vm->args_shapes[aic - 4u] == len) {
                        uint32_t sv; memcpy(&sv, o + 16 + (size_t)idx * 4u, 4);
                        *out_val = unpack_sv(cage, sv); return 1;
                    }
                }
                if (k == CELL_OBJECT && idx < 0x7fff0000u) {
                    const ByValEntry *be = inline_by_val_get_raw_4way(vm->by_val_get, len, 0x80000000u | idx);
                    if (be != NULL) return inline_by_val_get_read(cage, o, m >> 16, be, out_val);
                }
                if (k == CELL_ARRAY && (m & FLAG_ARRAY_HAS_INDEX_PROPS) == 0u && (m >> 16) <= 2u
                    && vm->array_push_clean_epoch == vm->proto_epoch) {
                    uint32_t apr, apo;
                    memcpy(&apr, o + 8, 4);
                    memcpy(&apo, o + 16, 4);
                    if (apr == vm->array_proto && apo == 0u) { *out_val = ETAG_UNDEFINED; return 1; }
                }
            }
        }
        if (ibex_try_get_by_val_int_fast(vm, cage, ov, kv, out_val)) return 1;
    } else if (((ov & PTAG_MASK) == PTAG_STRING) & (kv < UINT64_C(0x41e0000000000000))) {
        double kd = u64_to_f64(kv);
        int32_t si = (int32_t)kd;
        if ((double)si == kd) {
            uint32_t idx = (uint32_t)si;
            const uint8_t *sc = cage + (uint32_t)ov;
            uint32_t sm;
            memcpy(&sm, sc, 4);
            const uint8_t *sd;
            uint32_t sl, sb;
            if (str_raw_view(vm, cage, sc, sm, &sd, &sl, &sb)) {
                if (idx < sl) {
                    uint16_t cu;
                    if ((sm & FLAG_TWO_BYTE) == 0u) cu = sd[idx];
                    else memcpy(&cu, sd + (size_t)idx * 2u, 2);
                    if (cu < 128u) {
                        uint32_t cp = vm->ascii_chars[cu];
                        if (cp != 0u) { *out_val = PTAG_STRING | (uint64_t)cp; return 1; }
                    }
                }
            }
        }
    } else if (((ov & PTAG_MASK) == PTAG_OBJECT) & ((kv & PTAG_MASK) == PTAG_STRING)) {
        const uint8_t *o = cage + (uint32_t)ov;
        uint32_t m;
        memcpy(&m, o, 4);
        if ((m & 0xffu) == CELL_OBJECT) {
            uint32_t sh;
            memcpy(&sh, o + 4, 4);
            uint32_t kp = (uint32_t)kv;
            const ByValEntry *be = inline_by_val_lookup_2way(vm, (uint8_t *)cage, vm->by_val_get, sh, kp);
            if (be != NULL) return inline_by_val_get_read(cage, o, m >> 16, be, out_val);
            if (__builtin_expect(sh != 0u && sh == vm->null_proto_shape_id, 0)) {
                uint32_t op; memcpy(&op, o + 12, 4);
                if (op == 0u) { *out_val = ETAG_UNDEFINED; return 1; }
            }
        } else if ((m & 0xffu) == CELL_ARRAY) {
            uint32_t idx;
            if (parse_ascii_arr_idx(vm, cage, kv, &idx)) {
                uint32_t len;
                memcpy(&len, o + 4, 4);
                if (idx < len) {
                    uint32_t st;
                    memcpy(&st, o + 12, 4);
                    if (st != 0u) {
                        uint32_t sl;
                        memcpy(&sl, cage + st + 8, 4);
                        if (idx < sl) {
                            if ((m >> 16) == 0u) {
                                double dv;
                                memcpy(&dv, cage + st + 16 + (size_t)idx * 8u, 8);
                                *out_val = f64_to_u64(dv);
                                return 1;
                            } else {
                                uint32_t sv;
                                memcpy(&sv, cage + st + 16 + (size_t)idx * 4u, 4);
                                if (sv != SV_EMPTY) { *out_val = unpack_sv(cage, sv); return 1; }
                            }
                        }
                    }
                }
            }
        }
    } else if ((ov == ETAG_TRUE || ov == ETAG_FALSE) && (kv & PTAG_MASK) == PTAG_STRING) {
        if (ibex_try_get_by_val_bool_str(vm, (uint8_t *)cage, kv, out_val)) return 1;
    } else if (((ov & PTAG_MASK) == PTAG_OBJECT) & ((kv & ETAG_MASK) == ETAG_SYMBOL)) {
        uint32_t sym_id = (uint32_t)kv;
        if (sym_id < 0x7fffffffu) {
            const uint8_t *o = cage + (uint32_t)ov;
            uint64_t hdr;
            memcpy(&hdr, o, 8);
            uint32_t m = (uint32_t)hdr, k = m & 0xffu, mk = sym_id | 0x80000000u;
            if (k == CELL_OBJECT) {
                uint32_t sh = (uint32_t)(hdr >> 32);
                if (__builtin_expect(sh == vm->iter_obj_shape && sh != 0u, 0)) {
                    uint32_t ipr;
                    memcpy(&ipr, o + 12, 4);
                    return (ipr != 0u && ipr < 0x40000000u)
                        && ibex_aot_try_mega_get_key(vm, cage, NULL, 0x80000000u | ipr, 0u, mk, out_val) == 1;
                }
                return ibex_aot_try_mega_get_key(vm, cage, o, sh, m >> 16, mk, out_val) == 1;
            } else if (k == CELL_ARRAY) {
                uint32_t pr, po;
                memcpy(&pr, o + 8, 4);
                memcpy(&po, o + 16, 4);
                if (po == 0u && pr == vm->array_proto)
                    return ibex_aot_try_mega_get_key(vm, cage, NULL, SYNTH_SHAPE_ARRAY, 0u, mk, out_val) == 1;
            } else if (k == CELL_MAP) {
                uint32_t pr, po;
                memcpy(&pr, o + 8, 4);
                memcpy(&po, o + 16, 4);
                if (po == 0u && pr != 0u) {
                    uint32_t s = (pr == vm->map_proto) ? SYNTH_SHAPE_MAP : (pr < 0x3fffff00u ? (0xc0000000u | pr) : 0u);
                    if (s != 0u) return ibex_aot_try_mega_get_key(vm, cage, NULL, s, 0u, mk, out_val) == 1;
                }
            } else if (k == CELL_SET) {
                uint32_t pr, po;
                memcpy(&pr, o + 8, 4);
                memcpy(&po, o + 16, 4);
                if (po == 0u && pr != 0u) {
                    uint32_t s = (pr == vm->set_proto) ? SYNTH_SHAPE_SET : (pr < 0x3fffff00u ? (0xc0000001u | pr) : 0u);
                    if (s != 0u) return ibex_aot_try_mega_get_key(vm, cage, NULL, s, 0u, mk, out_val) == 1;
                }
            }
        }
    }
    return 0;
}

int ibex_aot_compact_put_by_val(
    VmState *vm,
    uint8_t *cage,
    uint64_t ov,
    uint64_t kv,
    uint64_t vv
) {
    if (__builtin_expect(((ov & PTAG_MASK) == PTAG_OBJECT) & (kv < FIRST_TAG_BITS), 1)) {
        uint8_t *o = cage + (uint32_t)ov;
        uint32_t m;
        memcpy(&m, o, 4);
        uint32_t k = m & 0xffu;
        double kd = u64_to_f64(kv);
        if (kd >= 0.0 && kd <= 2147483647.0) {
            int32_t si = (int32_t)kd;
            if ((double)si == kd) {
                uint32_t idx = (uint32_t)si, len;
                memcpy(&len, o + 4, 4);
                if (k == CELL_ARRAY && idx < len && (m & (FLAG_FROZEN | FLAG_ARRAY_HAS_INDEX_PROPS)) == 0u) {
                    uint32_t st;
                    memcpy(&st, o + 12, 4);
                    uint16_t ek = (uint16_t)(m >> 16);
                    if (st != 0u) {
                        if (ek == 0u && vv < FIRST_TAG_BITS) {
                            uint32_t dl;
                            memcpy(&dl, cage + st + 8, 4);
                            if (idx < dl) {
                                double dv = u64_to_f64(vv);
                                memcpy(cage + st + 16 + (size_t)idx * 8u, &dv, 8);
                                return 1;
                            }
                        } else if (ek == 1u || ek == 2u) {
                            if (inline_arr_sv_put_fast(vm, cage, o, ek, st, idx, vv)) return 1;
                        }
                    }
                } else if (k == CELL_ARRAY && idx == len && (m & (FLAG_FROZEN | FLAG_ARRAY_HAS_INDEX_PROPS)) == 0u) {
                    if (ibex_try_put_arr_append(vm, cage, (uint32_t)ov, o, m, len, vv)) return 1;
                } else if (k == CELL_TYPED_ARRAY && idx < len) {
                    if (inline_ta_put(vm, cage, o, m, idx, vv)) return 1;
                } else if (k == CELL_OBJECT && idx < 0x7fff0000u) {
                    const ByValEntry *be = inline_by_val_lookup_raw_2way(vm->by_val_put, len, 0x80000000u | idx);
                    if (be != NULL && inline_by_val_put_apply(vm, cage, (uint32_t)ov, o, m, be, vv)) return 1;
                }
            }
        }
        if (ibex_try_put_by_val_int_fast(vm, cage, ov, kv, vv)) return 1;
    } else if (((ov & PTAG_MASK) == PTAG_OBJECT) & ((kv & PTAG_MASK) == PTAG_STRING)) {
        uint32_t off = (uint32_t)ov;
        uint8_t *o = cage + off;
        uint32_t m;
        memcpy(&m, o, 4);
        if ((m & (0xffu | FLAG_FROZEN)) == CELL_OBJECT) {
            uint32_t sh;
            memcpy(&sh, o + 4, 4);
            uint32_t kp = (uint32_t)kv;
            const ByValEntry *be = inline_by_val_lookup_2way(vm, cage, vm->by_val_put, sh, kp);
            if (be != NULL && inline_by_val_put_apply(vm, cage, off, o, m, be, vv)) return 1;
        } else if ((m & 0xffu) == CELL_ARRAY && (m & (FLAG_FROZEN | FLAG_ARRAY_HAS_INDEX_PROPS)) == 0u) {
            uint32_t idx;
            if (parse_ascii_arr_idx(vm, cage, kv, &idx)) {
                uint32_t len;
                memcpy(&len, o + 4, 4);
                if (idx < len) {
                    uint32_t st;
                    memcpy(&st, o + 12, 4);
                    if (st != 0u) {
                        uint16_t ek = (uint16_t)(m >> 16);
                        if (ek == 0u && vv < FIRST_TAG_BITS) {
                            uint32_t dl;
                            memcpy(&dl, cage + st + 8, 4);
                            if (idx < dl) {
                                double dv = u64_to_f64(vv);
                                memcpy(cage + st + 16 + (size_t)idx * 8u, &dv, 8);
                                return 1;
                            }
                        } else if (ek == 1u || ek == 2u) {
                            if (inline_arr_sv_put_fast(vm, cage, o, ek, st, idx, vv)) return 1;
                        }
                    }
                }
            }
        }
    } else if (((ov & PTAG_MASK) == PTAG_OBJECT) & ((kv & ETAG_MASK) == ETAG_SYMBOL)) {
        uint32_t sym_id = (uint32_t)kv;
        if (sym_id < 0x7fffffffu) {
            uint32_t off = (uint32_t)ov;
            uint8_t *o = cage + off;
            uint64_t hdr;
            memcpy(&hdr, o, 8);
            uint32_t m = (uint32_t)hdr;
            if ((m & 0xffu) == CELL_OBJECT
                && inline_mega_put_key(vm, cage, off, o, m, (uint32_t)(hdr >> 32), sym_id | 0x80000000u, vv)) {
                return 1;
            }
        }
    }
    return 0;
}

extern int32_t ibex_dispatch_enter(
    VmState *vm,
    const uint8_t *ip,
    uint64_t *regs,
    uint8_t *cage,
    Pic4 *ics,
    uint32_t budget
);

/* Direct prepared-frame C JIT/AOT -> INT entry (`LLP 0030.002` §2.1):
 * bypasses Rust `ibex_aot_dispatch_interpreted` (`SlowEntryGuard` + redundant `ensure_verified`)
 * once `cfm->code != NULL` is proven, bounding mutual `JIT <-> INT` recursion via `jit_depth`! */
int32_t ibex_aot_enter_interp_prepared(
    VmState *vm,
    CallFrame *nxt,
    FuncExecMeta *cfm,
    uint64_t *out_ret
) {
    CallFrame *prev_entry = vm->entry_fp;
    vm->entry_fp = nxt;
    vm->fp = nxt;
    vm->status = DISPATCH_OK;
#ifdef IBEX_JIT
    vm->jit_depth++;
#endif
    int32_t cst = ibex_dispatch_enter(
        vm, cfm->code, nxt->regs, vm->cage_base, cfm->ics, vm->fuel_budget_left
    );
#ifdef IBEX_JIT
    vm->jit_depth--;
#endif
    vm->entry_fp = prev_entry;
    if (__builtin_expect(cst == DISPATCH_OK && out_ret != NULL, 1)) {
        *out_ret = vm->return_val;
    }
    return cst;
}

IBEX_ALWAYS_INLINE int32_t aot_compact_call_finish(
    VmState *vm,
    CallFrame *fp,
    FuncExecMeta *fm,
    uint32_t pc,
    uint32_t post_pc,
    uint64_t cv,
    uint64_t tv,
    uint64_t a0,
    uint64_t a1,
    const uint64_t *args,
    uint32_t argc,
    uint8_t dst,
    int reg_args,
    uint64_t *out_ret
) {
    uint8_t *cage = vm->cage_base;
    if (__builtin_expect((cv & PTAG_MASK) == PTAG_OBJECT, 1)) {
        uint8_t *cl = cage + (uint32_t)cv;
        uint64_t cw0;
        memcpy(&cw0, cl, 8);
        uint32_t kind = (uint32_t)cw0 & 0xffu;
        if (__builtin_expect(kind == CELL_CLOSURE, 1)) {
            uint32_t cl_mod;
            memcpy(&cl_mod, cl + 20, 4);
            if (__builtin_expect(cl_mod == vm->cur_module_id, 1)) {
                uint32_t cfid = (uint32_t)(cw0 >> 32);
                if (__builtin_expect(cfid < vm->num_funcs, 1)) {
                    FuncExecMeta *cfm = &vm->funcs[cfid];
                    if (__builtin_expect((cfm->flags & FUNC_FLAG_CLASS_CTOR) == 0u, 1)) {
                        if (__builtin_expect(cfm->code == NULL, 0)) {
                            vm->fp = fp;
                            vm->cur_ip = fm->code + pc;
                            if (!ibex_slow_verify_fn(vm, cfid)) return vm->status;
                            cfm = &vm->funcs[cfid];
                        }
                        CallFrame *nxt = fp + 1;
                        uint64_t *nr = fp->regs + fp->num_regs;
                        uint16_t nregs = cfm->num_regs;
                        uint16_t fregs = argc > (uint32_t)nregs ? (uint16_t)argc : nregs;
                        if (__builtin_expect(nxt >= vm->frames_end
                            || (size_t)(vm->reg_stack_end - nr) < (size_t)fregs
                            || vm->aot_depth >= IBEX_AOT_MAX_DEPTH, 0)) {
                            (void)ibex_slow_stack_overflow(vm);
                            return DISPATCH_THROW;
                        }
                        if (reg_args) {
                            if (argc >= 1u) nr[0] = a0;
                            if (argc >= 2u) nr[1] = a1;
                        } else {
                            for (uint32_t i = 0; i < argc; i++) nr[i] = args[i];
                        }
                        aot_fill_undef_fast(nr, argc, nregs);
                        nxt->saved_ip = fm->code + post_pc;
                        nxt->saved_regs = fp->regs;
                        nxt->saved_ics = fm->ics;
                        nxt->regs = nr;
                        nxt->closure = cv;
                        nxt->this_val = tv;
                        uint64_t fmeta = (uint64_t)cfid | ((uint64_t)fregs << 32) | ((uint64_t)dst << 48);
                        memcpy(&nxt->fn_id, &fmeta, 8);
                        nxt->argc = argc;
                        nxt->mod_id = vm->cur_module_id;
                        uint32_t budget = vm->fuel_budget_left;
                        if (__builtin_expect(--budget == 0u, 0)) {
                            vm->fp = nxt;
                            vm->cur_ip = cfm->code;
                            budget = ibex_slow_budget(vm);
                            if (__builtin_expect(budget == 0u, 0)) {
                                vm->paused_regs = nr;
                                vm->paused_ics = cfm->ics;
                                vm->fuel_budget_left = 0u;
                                return DISPATCH_BUDGET;
                            }
                        }
                        vm->fp = nxt;
                        vm->fuel_budget_left = budget;
                        int32_t cst;
                        if (__builtin_expect(cfm->aot_fn != NULL, 1)) {
                            vm->aot_depth++;
                            cst = cfm->aot_fn(vm, nxt, out_ret);
                            vm->aot_depth--;
#ifdef IBEX_JIT
                        } else if (vm->jit_fns != NULL && vm->jit_depth < IBEX_AOT_MAX_DEPTH) {
                            IbexAotFn jf = vm->jit_fns[cfid];
                            if (jf == NULL && vm->jit_hotness != NULL) {
                                uint16_t hc = vm->jit_hotness[cfid];
                                if (hc != 0xffffu && --vm->jit_hotness[cfid] == 0u) {
                                    vm->fp = fp;
                                    vm->cur_ip = fm->code + pc;
                                    jf = ibex_slow_jit_compile(vm, cfid);
                                    vm->fp = nxt;
                                }
                            }
                            if (jf != NULL) {
                                vm->jit_depth++;
                                cst = jf(vm, nxt, out_ret);
                                vm->jit_depth--;
                            } else {
                                cst = ibex_aot_enter_interp_prepared(vm, nxt, cfm, out_ret);
                            }
#endif
                        } else {
                            cst = ibex_aot_enter_interp_prepared(vm, nxt, cfm, out_ret);
                        }
                        if (__builtin_expect(cst != DISPATCH_BUDGET, 1)) vm->fp = fp;
                        return cst;
                    }
                }
            }
        } else if (kind == CELL_NATIVE_FN && argc <= 4u) {
            uint64_t ab[2] = { a0, a1 };
            const uint64_t *ap = reg_args ? (argc ? ab : NULL) : args;
            uint32_t nbid = (uint32_t)(cw0 >> 32);
            if (nbid == BID_INVOKE_HOST_CAP) {
                if (ibex_try_call_cap_fast(vm, cl, cw0, ap, argc, out_ret)) return DISPATCH_OK;
            } else if ((nbid >= BID_DATAVIEW_GET_INT8 && nbid <= BID_DATAVIEW_GET_FLOAT64) || (nbid >= BID_DATAVIEW_SET_INT8 && nbid <= BID_DATAVIEW_SET_FLOAT64)) {
                if (ibex_try_call_dataview_fast(vm, cage, nbid, tv, ap, argc, out_ret)) return DISPATCH_OK;
            } else if (nbid != BID_INVOKE_EXTERNAL_NATIVE && argc <= 3u) {
                if (ibex_try_call_native_fast(vm, cage, nbid, tv, ap, argc, out_ret)) return DISPATCH_OK;
            }
        }
    }
    uint64_t ab[2] = { a0, a1 };
    const uint64_t *ap = reg_args ? (argc ? ab : NULL) : args;
    vm->fp = fp;
    vm->cur_ip = fm->code + pc;
    *out_ret = ibex_aot_call_native_or_hof(vm, cv, tv, ap, argc);
    return vm->status;
}

int32_t ibex_aot_compact_call_noleaf(
    VmState *vm,
    CallFrame *fp,
    FuncExecMeta *fm,
    uint32_t pc,
    uint32_t post_pc,
    uint64_t cv,
    uint64_t tv,
    const uint64_t *args,
    uint32_t argc,
    uint8_t dst,
    uint64_t *out_ret
) {
    return aot_compact_call_finish(
        vm, fp, fm, pc, post_pc, cv, tv, ETAG_UNDEFINED, ETAG_UNDEFINED, args, argc, dst, 0, out_ret
    );
}

int32_t ibex_aot_compact_call_reg_noleaf(
    VmState *vm,
    CallFrame *fp,
    FuncExecMeta *fm,
    uint32_t pc,
    uint32_t post_pc,
    uint64_t cv,
    uint64_t tv,
    uint64_t a0,
    uint64_t a1,
    uint32_t argc,
    uint8_t dst,
    uint64_t *out_ret
) {
    if (__builtin_expect(argc > 2u, 0)) __builtin_trap();
    return aot_compact_call_finish(
        vm, fp, fm, pc, post_pc, cv, tv, a0, a1, NULL, argc, dst, 1, out_ret
    );
}

int32_t ibex_aot_compact_get_id_slow(
    VmState *vm,
    CallFrame *fp,
    FuncExecMeta *fm,
    uint32_t pc,
    uint32_t post_pc,
    uint64_t ov,
    uint16_t atom,
    Pic4 *pic,
    uint8_t dst,
    int gk,
    uint64_t *io_cr
) {
    if (gk == 2) {
        return ibex_aot_compact_call_noleaf(vm, fp, fm, pc, post_pc, *io_cr, ov, NULL, 0u, dst, io_cr);
    }
    vm->fp = fp;
    vm->cur_ip = fm->code + pc;
    *io_cr = ibex_slow_get_by_id(vm, ov, atom, pic);
    return vm->status;
}

int32_t ibex_aot_compact_construct(
    VmState *vm,
    CallFrame *fp,
    FuncExecMeta *fm,
    uint32_t pc,
    uint32_t post_pc,
    uint64_t cv,
    const uint64_t *args,
    uint32_t argc,
    uint8_t dst,
    uint64_t *out_ret
) {
    uint8_t *cage = vm->cage_base;
    if (__builtin_expect(!vm->gc_stress && vm->nursery_ptr + 64u <= vm->nursery_end
        && (cv & PTAG_MASK) == PTAG_OBJECT, 1)) {
        const uint8_t *cl = cage + (uint32_t)cv;
        uint64_t cw0;
        memcpy(&cw0, cl, 8);
        if (__builtin_expect((uint8_t)cw0 == CELL_CLOSURE, 1)) {
            uint32_t ish, cpr, cmod;
            memcpy(&ish, cl + 12, 4);
            memcpy(&cpr, cl + 16, 4);
            memcpy(&cmod, cl + 20, 4);
            if (__builtin_expect(ish != 0u && cpr != 0u && cmod == vm->cur_module_id, 1)) {
                const uint8_t *pr = cage + cpr;
                uint64_t phdr;
                memcpy(&phdr, pr, 8);
                uint32_t pm = (uint32_t)phdr, psh = (uint32_t)(phdr >> 32), psl = 0xffffffffu;
                if (psh != 0u) {
                    if (vm->ctor_proto_shapes[0] == psh) psl = vm->ctor_proto_slots[0];
                    else if (vm->ctor_proto_shapes[1] == psh) psl = vm->ctor_proto_slots[1];
                    else if (vm->ctor_proto_shapes[2] == psh) psl = vm->ctor_proto_slots[2];
                    else if (vm->ctor_proto_shapes[3] == psh) psl = vm->ctor_proto_slots[3];
                }
                if (__builtin_expect(psl < (pm >> 16), 1)) {
                    uint32_t psv;
                    memcpy(&psv, pr + 16 + (size_t)psl * 4u, 4);
                    uint64_t proto_v = unpack_sv(cage, psv);
                    if (__builtin_expect((proto_v & PTAG_MASK) == PTAG_OBJECT && cage[(uint32_t)proto_v] == CELL_OBJECT, 1)) {
                        uint32_t cfid = (uint32_t)(cw0 >> 32);
                        if (__builtin_expect(cfid < vm->num_funcs && vm->funcs[cfid].code != NULL
                            && (vm->funcs[cfid].flags & FUNC_FLAG_NON_CONSTRUCTOR_MASK) == 0u
                            && vm->aot_depth < IBEX_AOT_MAX_DEPTH, 1)) {
                            FuncExecMeta *cfm = &vm->funcs[cfid];
                            CallFrame *nxt = fp + 1;
                            uint64_t *nr = fp->regs + fp->num_regs;
                            uint16_t nregs = cfm->num_regs;
                            uint16_t fregs = argc > (uint32_t)nregs ? (uint16_t)argc : nregs;
                            if (__builtin_expect(nxt < vm->frames_end && (size_t)(vm->reg_stack_end - nr) >= (size_t)fregs, 1)) {
                                uint32_t off = vm->nursery_ptr;
                                vm->nursery_ptr = off + 64u;
                                uint8_t *inst = cage + off;
                                uint64_t iw0 = (uint64_t)(CELL_OBJECT | (12u << 16)) | ((uint64_t)ish << 32);
                                uint64_t iw1 = ((uint64_t)(uint32_t)proto_v) << 32;
                                uint64_t emp2 = (uint64_t)SV_EMPTY | ((uint64_t)SV_EMPTY << 32);
                                memcpy(inst, &iw0, 8); memcpy(inst + 8, &iw1, 8);
                                memcpy(inst + 16, &emp2, 8); memcpy(inst + 24, &emp2, 8);
                                memcpy(inst + 32, &emp2, 8); memcpy(inst + 40, &emp2, 8);
                                memcpy(inst + 48, &emp2, 8); memcpy(inst + 56, &emp2, 8);
                                for (uint32_t i = 0; i < argc; i++) nr[i] = args[i];
                                aot_fill_undef_fast(nr, argc, nregs);
                                nxt->saved_ip = fm->code + post_pc;
                                nxt->saved_regs = fp->regs;
                                nxt->saved_ics = fm->ics;
                                nxt->regs = nr;
                                nxt->closure = cv;
                                nxt->this_val = PTAG_OBJECT | (uint64_t)off;
                                uint32_t call_len = (post_pc > pc && (post_pc - pc) <= 255u) ? (post_pc - pc) : 0u;
                                uint64_t fmeta = (uint64_t)cfid | ((uint64_t)fregs << 32) | ((uint64_t)dst << 48) | ((uint64_t)call_len << 56);
                                memcpy(&nxt->fn_id, &fmeta, 8);
                                nxt->argc = argc;
                                nxt->mod_id = cmod | 0x80000000u;
                                uint32_t budget = vm->fuel_budget_left;
                                if (__builtin_expect(--budget == 0u, 0)) {
                                    vm->fp = nxt;
                                    vm->cur_ip = cfm->code;
                                    budget = ibex_slow_budget(vm);
                                    if (__builtin_expect(budget == 0u, 0)) {
                                        vm->paused_regs = nr;
                                        vm->paused_ics = cfm->ics;
                                        vm->fuel_budget_left = 0u;
                                        return DISPATCH_BUDGET;
                                    }
                                }
                                vm->fp = nxt;
                                vm->fuel_budget_left = budget;
                                int32_t cst;
#ifdef IBEX_JIT
                                if (__builtin_expect(cfm->aot_fn != NULL, 0)) {
                                    vm->aot_depth++;
                                    cst = cfm->aot_fn(vm, nxt, out_ret);
                                    vm->aot_depth--;
                                } else if (vm->jit_fns != NULL && vm->jit_depth < IBEX_AOT_MAX_DEPTH) {
                                    IbexAotFn jf = vm->jit_fns[cfid];
                                    if (jf == NULL && vm->jit_hotness != NULL) {
                                        uint16_t hc = vm->jit_hotness[cfid];
                                        if (hc != 0xffffu && --vm->jit_hotness[cfid] == 0u) {
                                            vm->fp = fp;
                                            vm->cur_ip = fm->code + pc;
                                            jf = ibex_slow_jit_compile(vm, cfid);
                                            vm->fp = nxt;
                                        }
                                    }
                                    if (jf != NULL) {
                                        vm->jit_depth++;
                                        cst = jf(vm, nxt, out_ret);
                                        vm->jit_depth--;
                                    } else {
                                        cst = ibex_aot_enter_interp_prepared(vm, nxt, cfm, out_ret);
                                    }
                                } else {
                                    cst = ibex_aot_enter_interp_prepared(vm, nxt, cfm, out_ret);
                                }
#else
                                if (__builtin_expect(cfm->aot_fn != NULL, 1)) {
                                    vm->aot_depth++;
                                    cst = cfm->aot_fn(vm, nxt, out_ret);
                                    vm->aot_depth--;
                                } else {
                                    cst = ibex_aot_enter_interp_prepared(vm, nxt, cfm, out_ret);
                                }
#endif
                                if (__builtin_expect(cst != DISPATCH_BUDGET, 1)) vm->fp = fp;
                                if (__builtin_expect(cst == DISPATCH_OK && ((*out_ret) & PTAG_MASK) != PTAG_OBJECT, 0)) {
                                    if (__builtin_expect((cfm->flags & FUNC_FLAG_DERIVED_CTOR) != 0u, 0)) {
                                        vm->cur_ip = fm->code + pc;
                                        ibex_slow_derived_ctor_bad_ret(vm, *out_ret);
                                        return DISPATCH_THROW;
                                    }
                                    *out_ret = nxt->this_val;
                                }
                                return cst;
                            }
                        }
                    }
                }
            }
        } else if ((uint8_t)cw0 == CELL_NATIVE_FN) {
            uint32_t nbid = (uint32_t)(cw0 >> 32);
            if (argc <= 1u && nbid == BID_ARRAY_CTOR && inline_try_array_ctor_fast(vm, cage, args, argc, out_ret)) return DISPATCH_OK;
            if ((nbid == BID_WEAKMAP_CTOR || nbid == BID_MAP_CTOR || nbid == BID_SET_CTOR) && argc <= 1u
                && ibex_try_construct_coll_fast(vm, cage, nbid, args, argc, out_ret)) return DISPATCH_OK;
            if (argc == 1u && nbid == BID_SET_CTOR
                && ibex_try_new_set_from_array_fast(vm, cage, args[0], out_ret)) return DISPATCH_OK;
            if (argc >= 1u && nbid == BID_PROMISE_CTOR) {
                uint32_t budget = vm->fuel_budget_left;
                int pk = ibex_try_construct_promise_fast(vm, cage, fp, fm->code + post_pc, args[0], &budget, out_ret);
                vm->fuel_budget_left = budget;
                if (pk == 1) return DISPATCH_OK;
                if (pk == 2) return vm->status;
            }
        }
    }
    *out_ret = ibex_slow_construct(vm, cv, args, argc);
    return vm->status;
}

/*
 * Fast-path + slow-path wrappers for `OP_ITER_OPEN` / `OP_ITER_NEXT` / `OP_ITER_CLOSE`
 * called from `crates/ibex-ssa` JIT code (`for..of` loops).
 */
int32_t ibex_jit_iter_open(VmState *vm, uint64_t src, uint64_t *out_iter) {
    uint8_t *cage = vm->cage_base;
    if (__builtin_expect(ibex_try_iter_open_fast(vm, cage, src, out_iter), 1)) {
        return DISPATCH_OK;
    }
    *out_iter = ibex_slow_iter_open(vm, src);
    return vm->status;
}

extern int ibex_try_iter_next_closure_fast(VmState *vm, uint8_t *cage, CallFrame *fp, const uint8_t *ret_ip, uint64_t iter_v, uint64_t next_v, uint32_t *io_budget, uint64_t *out_val);

/* Returns: 0 = stepped (*out_val written), 1 = exhausted, <0 = error (status in vm->status). */
int32_t ibex_jit_iter_next(VmState *vm, uint64_t iter_v, uint64_t next_v, uint64_t *out_val) {
    uint8_t *cage = vm->cage_base;
    int fk = ibex_try_iter_next_raw(vm, cage, iter_v, next_v, out_val);
    if (__builtin_expect(fk == 1, 1)) return 0;
    if (fk == 2) return 1;
    if (vm->fp != NULL) {
        uint32_t budget = vm->fuel_budget_left;
        int ck = ibex_try_iter_next_closure_fast(vm, cage, vm->fp, vm->cur_ip, iter_v, next_v, &budget, out_val);
        vm->fuel_budget_left = budget;
        if (ck == 1) return 0;
        if (ck == 2) return 1;
        if (ck == 3) return -1;
    }
    uint32_t done = ibex_slow_iter_next(vm, iter_v, next_v, out_val);
    if (__builtin_expect(vm->status != DISPATCH_OK, 0)) return -1;
    return done ? 1 : 0;
}

int32_t ibex_jit_iter_close(VmState *vm, uint64_t iter_v, uint32_t flags) {
    uint8_t *cage = vm->cage_base;
    if (__builtin_expect(ibex_try_iter_close_fast(vm, cage, iter_v), 1)) {
        return DISPATCH_OK;
    }
    if (vm->fp != NULL) {
        uint32_t budget = vm->fuel_budget_left;
        int ck = ibex_try_iter_close_closure_fast(vm, cage, vm->fp, vm->cur_ip, iter_v, flags, &budget);
        vm->fuel_budget_left = budget;
        if (ck == 1) return DISPATCH_OK;
        if (ck == 2) return vm->status;
    }
    ibex_slow_iter_close(vm, iter_v, flags);
    return vm->status;
}
