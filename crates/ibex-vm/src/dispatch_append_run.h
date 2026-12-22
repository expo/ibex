/* @ref LLP 0037.000#110 — shared by the interpreter, JIT and C11 AOT.
 * The caller has guarded the live writer, source and fuel limit. Only
 * inline strings can join the run, so no input can alias the external
 * tail. Before the first copy prove space for the single result cell.
 * Every successful prefix is committed, including at a capacity miss. */
#ifndef IBEX_DISPATCH_APPEND_H
#define IBEX_DISPATCH_APPEND_H
static uint32_t ibex_try_append_inline_run(VmState *vm, uint8_t *cage, uint64_t acc,
    const uint8_t *slots, uint64_t *out, uint32_t count) {
    const uint8_t *a = cage + (uint32_t)acc;
    uint32_t am, ext, handle, used, units, bytes;
    const uint8_t *base;
    memcpy(&am, a, 4);
    if ((am & (0xffu | FLAG_EXTERNAL | FLAG_HOST_ARENA | FLAG_COW)) !=
        (CELL_STRING_EXT | FLAG_EXTERNAL) || vm->gc_stress || !vm->str_append_base ||
        vm->nursery_ptr > vm->nursery_end || vm->nursery_end - vm->nursery_ptr < 32u ||
        count < 2u || !str_raw_view(vm, cage, a, am, &base, &units, &bytes)) return 0;
    memcpy(&ext, a + OFF_STR_EXT_EXT_ID, 4);
    memcpy(&handle, a + OFF_STR_EXT_EPT, 4);
    memcpy(&used, a + OFF_STR_EXT_BYTE_LEN, 4);
    if (ext != vm->str_append_ext_id || handle != vm->str_append_ept_handle ||
        base != vm->str_append_base || used != bytes || used != vm->str_append_used ||
        used > vm->str_append_cap || units > 0x3fffffffu || !units) return 0;

    uint32_t wide = am & FLAG_TWO_BYTE;
    uint32_t n = 0;
    for (; n < count; n++) {
        uint32_t sv = rd_u32(slots + (size_t)n * 4u);
        if ((sv & STAG_MASK) != STAG_STRING) break;
        const uint8_t *s = cage + (sv & ~STAG_MASK);
        uint32_t meta, len, size;
        const uint8_t *data;
        memcpy(&meta, s, 4);
        if ((meta & 0xffu) != CELL_STRING_INLINE || ((meta & FLAG_TWO_BYTE) && !wide) ||
            !str_raw_view(vm, cage, s, meta, &data, &len, &size) || len > 0x3fffffffu - units) break;
        uint32_t extra = wide ? len * 2u : len;
        if (extra > vm->str_append_cap - used) break;
        uint8_t *dst = vm->str_append_base + used;
        if (size == extra) memcpy(dst, data, size);
        else for (uint32_t i = 0; i < len; ++i) {
            uint16_t x = data[i];
            memcpy(dst + 2u * i, &x, 2);
        }
        units += len;
        used += extra;
    }
    if (n == 0u) return 0;
    *out = acc;
    if (used != bytes) {
        uint32_t off = vm->nursery_ptr;
        vm->nursery_ptr = off + 32u;
        uint64_t cell[4] = {
            (uint64_t)(CELL_STRING_EXT | FLAG_EXTERNAL | wide) | ((uint64_t)units << 32),
            (uint64_t)ext << 32, handle, used
        };
        memcpy(cage + off, cell, sizeof(cell));
        vm->str_append_used = used;
        *out = PTAG_STRING | off;
    }
    return n;
}
#endif
