#ifndef IBEX_PACKED_ROWS
#define IBEX_PACKED_ROWS
/* @ref LLP 0037.000#55 — a descriptor lives only until the next effect. */
/* @ref LLP 0037.000#67 — a megamorphic miss is valid for this shape,
 * module key and current prototype epoch only. No hint survives an effect. */
/* @ref LLP 0024#242-property-access — do not bypass the local lookup on
 * cold sites or after a walk has made a cache hit observable through fuel. */
static inline int row_shared_misses(const VmState *vm, const FuncExecMeta *leaf,
                                    uint8_t first, uint8_t second) {
    return !vm->lean_deep_chain && leaf->ics[first].entries[3].shape_id &&
           leaf->ics[second].entries[3].shape_id;
}
static inline int row_absent(const VmState *vm, uint32_t shape, uint16_t atom) {
    if (!shape) return 0;
    uint32_t key = (vm->cur_module_id << 16) | atom;
    uint32_t base = ((shape * 2654435761u) ^ (key * 40503u)) & 4094u;
    const MegaGetEntry *entry = vm->mega_get + base;
    if (entry->shape_id != shape || entry->mod_key != key) ++entry;
    return entry->shape_id == shape && entry->mod_key == key &&
           entry->kind_epoch == ((vm->proto_epoch << 8) | PIC_ABSENT);
}
/* @ref LLP 0037.000#99 — a dynamic miss still requires the current
 * receiver shape and key identity. A colliding first way with the same
 * shape goes back to the ordinary ordered lookup, including string equality. */
static inline int row_missing(const VmState *vm, const uint8_t *cage, uint64_t obj,
                              uint32_t key, uint32_t hash, uint16_t first, uint16_t second) {
    if ((obj & PTAG_MASK) != PTAG_OBJECT || cage[(uint32_t)obj] != CELL_OBJECT) return 0;
    uint32_t shape = rd_u32(cage + (uint32_t)obj + OFF_HDR_EXTRA);
    uint32_t index = ((shape * 2654435761u) ^ hash) & 4094u;
    const ByValEntry *entry = vm->by_val_get + index;
    if (entry->shape_id != shape) ++entry;
    return entry->shape_id == shape && entry->key_str == key &&
        (entry->slot_kind >> 24) == PIC_ABSENT &&
        row_absent(vm, shape, first) && row_absent(vm, shape, second);
}
typedef struct { uint32_t length, owner; uint8_t *slots; } PackedRows;
static inline int row_view(uint8_t *cage, uint64_t value, int write, PackedRows *out) {
    if ((value & PTAG_MASK) != PTAG_OBJECT) return 0;
    uint8_t *a = cage + (uint32_t)value;
    uint32_t h = rd_u32(a), owner = rd_u32(a + OFF_ARR_STORAGE);
    if ((h & (255u | FLAG_ARRAY_HAS_INDEX_PROPS)) != CELL_ARRAY || ((h >> 16) != 1u && (h >> 16) != 2u) ||
        (write && (h & FLAG_FROZEN)) || !owner) return 0;
    uint32_t length = rd_u32(a + OFF_HDR_EXTRA);
    if (length > rd_u32(cage + owner + OFF_SVA_LEN) ||
        length > rd_u32(cage + owner + OFF_HDR_EXTRA)) return 0;
    *out = (PackedRows){length, owner, cage + owner + OFF_SVA_SLOTS};
    return 1;
}

static inline int row_read(const uint8_t *cage, const PackedRows *a, uint32_t index, uint64_t *out) {
    if (index >= a->length) return 0;
    uint32_t sv = rd_u32(a->slots + (size_t)index * 4u);
    if (sv == SV_EMPTY) return 0;
    *out = unpack_sv(cage, sv);
    return 1;
}

static inline int row_can_store(const PackedRows *a, uint32_t index, uint64_t value, uint32_t *sv) {
    return index < a->length && rd_u32(a->slots + (size_t)index * 4u) != SV_EMPTY &&
        value != ETAG_EMPTY && (value & PTAG_MASK) != PTAG_CELL && pack_sv_noalloc(value, sv);
}
static inline void row_store(VmState *vm, uint8_t *cage, const PackedRows *a, uint32_t index, uint32_t sv) {
    /* Read at the actual write, since an earlier output can alias this one. */
    if (sv == SV_UNDEFINED && rd_u32(a->slots + (size_t)index * 4u) == SV_UNDEFINED) return;
    memcpy(a->slots + (size_t)index * 4u, &sv, 4);
    check_write_barrier(vm, cage, a->owner, sv);
}
#endif
