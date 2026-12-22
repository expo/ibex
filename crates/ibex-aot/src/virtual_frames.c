/* @ref LLP 0037.000#86 — probes never run accessors or take a safepoint.
 * Data-only slot hits may be used on either side of a committed write. */
IBEX_ALWAYS_INLINE int vf_read(const VmState *vm, uint64_t v, const Pic4 *pic, uint16_t atom, uint64_t *out) {
    const uint8_t *c = vm->cage_base;
    if ((v & PTAG_MASK) != PTAG_OBJECT) return 0;
    const uint8_t *o = c + (uint32_t)v;
    if (*o != CELL_OBJECT && *o != CELL_TYPED_ARRAY) return 0;
    const PicEntry *p = pic->entries;
    if (*o == CELL_OBJECT && p->shape_id && p->shape_id == rd_u32(o + OFF_HDR_EXTRA)) {
        unsigned kind = (uint8_t)p->kind_epoch;
        if (kind == PIC_OWN_INLINE || kind == PIC_OWN_OVERFLOW) {
            uint32_t slot = p->slot + (kind == PIC_OWN_OVERFLOW ? p->aux_u32 : 0u);
            return inline_read_own_slot(c, o, rd_u32(o) >> 16, slot, out);
        }
        if (kind == PIC_PROTO_INLINE && (p->kind_epoch >> 8) == (vm->proto_epoch & 0x00ffffffu)) {
            *out = unpack_sv(c, rd_u32(c + p->aux_u32 + OFF_OBJ_SLOTS + 4u * p->slot));
            return 1;
        }
    }
    return ibex_aot_compact_get_by_id(vm, c, v, atom, pic, out) == 1;
}

/* A warmed PutById, never a read cache, proves the descriptor writable.
 * Only a nonnegative SMI can commit. No heap edge or shape can change. */
IBEX_ALWAYS_INLINE int vf_store(uint8_t *c, uint64_t v, const Pic4 *pic, uint64_t val) {
    if ((v & PTAG_MASK) != PTAG_OBJECT || val > f64_to_u64(268435455.0)) return 0;
    uint8_t *o = c + (uint32_t)v;
    uint32_t m = rd_u32(o);
    if ((m & (255u | FLAG_FROZEN | FLAG_NON_EXTENSIBLE | FLAG_IMMUTABLE_PROTO)) != CELL_OBJECT) return 0;
    const PicEntry *p = pic->entries;
    if (!p->shape_id || p->shape_id != rd_u32(o + OFF_HDR_EXTRA)) return 0;
    uint32_t kind = (uint8_t)p->kind_epoch, pos = p->slot;
    if (kind == PIC_OWN_OVERFLOW) pos += p->aux_u32;
    else if (kind != PIC_OWN_INLINE) return 0;
    uint32_t n = (uint32_t)u64_to_f64(val);
    if (pos >= (m >> 16) || (double)n != u64_to_f64(val)) return 0;
    uint32_t packed = (n << 3) | STAG_SMI;
    memcpy(o + OFF_OBJ_SLOTS + 4u * pos, &packed, 4);
    return 1;
}

IBEX_ALWAYS_INLINE int vf_index(const VmState *vm, uint64_t v, uint64_t key, uint64_t *out) {
    uint32_t length;
    const uint8_t *slots;
    if (!vf_dense(vm, v, &length, &slots) || key >= f64_to_u64((double)length)) return 0;
    uint32_t i = (uint32_t)u64_to_f64(key);
    if ((double)i != u64_to_f64(key)) return 0;
    uint32_t sv = rd_u32(slots + (size_t)i * 4u);
    if (sv == SV_EMPTY) return 0;
    *out = unpack_sv(vm->cage_base, sv);
    return 1;
}
