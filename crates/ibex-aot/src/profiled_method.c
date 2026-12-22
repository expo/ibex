/* @ref LLP 0037.000#91 — try the first live prototype cache entry
 * before the full lookup. Read the current method even on a shape hit. */
IBEX_ALWAYS_INLINE int aot_profiled_method(
    const VmState *vm, const uint8_t *cage, uint64_t receiver,
    uint16_t atom, const Pic4 *pic, uint64_t *out
) {
    if (__builtin_expect((receiver & PTAG_MASK) == PTAG_OBJECT, 1)) {
        const PicEntry *e = pic->entries;
        const uint8_t *o = cage + (uint32_t)receiver;
        if (*o == CELL_OBJECT && e->shape_id && e->shape_id == rd_u32(o + OFF_HDR_EXTRA)) {
            uint32_t epoch = vm->proto_epoch << 8;
            uint32_t sv = 0;
            if (e->kind_epoch == (epoch | PIC_PROTO_INLINE)) {
                sv = rd_u32(cage + e->aux_u32 + OFF_OBJ_SLOTS + 4u * e->slot);
            } else if (e->kind_epoch == (epoch | PIC_PROTO_OVERFLOW)) {
                uint32_t storage = rd_u32(cage + e->aux_u32 + OFF_OBJ_OVERFLOW);
                if (storage && e->slot < rd_u32(cage + storage + OFF_SVA_LEN))
                    sv = rd_u32(cage + storage + OFF_SVA_SLOTS + 4u * e->slot);
            }
            if (sv && (sv & STAG_MASK) == STAG_OBJECT) {
                *out = PTAG_OBJECT | sv;
                return 1;
            }
        }
    }
    return ibex_aot_get_callee(vm, cage, receiver, atom, pic, out);
}
