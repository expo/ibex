/* @ref LLP 0004#captured-string-appends — commit complete calls before returning to the header. */
#ifndef IBEX_AOT_APPEND_LOOP
#define IBEX_AOT_APPEND_LOOP
/* Most pieces are short. Two overlapping stores copy both ends without
 * reading a single byte of padding or writing past the buffer limit. */
IBEX_ALWAYS_INLINE void ibex_append_bytes(uint8_t *dst, const uint8_t *src, uint32_t n) {
    if (n == 1u) *dst = *src;
    else if (n >= 16u) memcpy(dst, src, n);
    else if (n >= 8u) {
        memcpy(dst, src, 8);
        memcpy(dst + n - 8u, src + n - 8u, 8);
    } else if (n >= 4u) {
        memcpy(dst, src, 4);
        memcpy(dst + n - 4u, src + n - 4u, 4);
    } else if (n >= 2u) {
        memcpy(dst, src, 2);
        memcpy(dst + n - 2u, src + n - 2u, 2);
    }
}

/* @ref LLP 0004#captured-string-appends — a one-byte run can advance a
 * single cursor without converting between byte and code-unit offsets. */
IBEX_ALWAYS_INLINE uint32_t ibex_append_latin1(uint8_t *cage, const uint8_t *slots,
    uint32_t count, uint8_t *dst, uint32_t room, uint32_t *used) {
    uint32_t n = 0, pos = *used;
    for (; n < count; ++n) {
        uint32_t sv = rd_u32(slots + n * 4u);
        if ((sv & STAG_MASK) != STAG_STRING) break;
        const uint8_t *s = cage + (sv & ~STAG_MASK);
        uint32_t len = rd_u32(s + 4);
        if ((rd_u32(s) & (0xffu | FLAG_TWO_BYTE)) != CELL_STRING_INLINE ||
            len != rd_u32(s + OFF_STR_INLINE_BYTE_LEN) || len > room - pos) break;
        ibex_append_bytes(dst + pos, s + OFF_STR_INLINE_DATA, len);
        pos += len;
    }
    *used = pos;
    return n;
}

/* @ref LLP 0004#captured-string-appends — build one unpublished prefix
 * before switching to geometric external growth. No input aliases the
 * bytes above the current bump pointer. */
static uint32_t ibex_aot_append_prefix(VmState *vm, uint8_t *cage,
    const uint8_t *slots, uint32_t count, uint64_t *result) {
    const uint8_t *left = cage + (uint32_t)*result;
    uint32_t off = vm->nursery_ptr;
    if (*left != CELL_STRING_INLINE || count < 8u || off >= vm->nursery_end) return 0;
    uint32_t room = (vm->nursery_end - off) & ~7u;
    if (room < OFF_STR_INLINE_DATA + 256u) return 0;
    room -= OFF_STR_INLINE_DATA;
    if (room > 16352u) room = 16352u;
    uint32_t wide = !!(rd_u32(left) & FLAG_TWO_BYTE), units = rd_u32(left + 4);
    if (units > (room >> wide) || (units << wide) > rd_u32(left + OFF_STR_INLINE_BYTE_LEN)) return 0;
    uint8_t *out = cage + off + OFF_STR_INLINE_DATA;
    memcpy(out, left + OFF_STR_INLINE_DATA, units << wide);
    uint32_t n = wide ? 0 : ibex_append_latin1(cage, slots, count, out, room, &units);
    for (; n < count; ++n) {
        uint32_t sv = rd_u32(slots + n * 4u);
        if ((sv & STAG_MASK) != STAG_STRING) break;
        const uint8_t *s = cage + (sv & ~STAG_MASK);
        uint32_t kind = rd_u32(s), len = rd_u32(s + 4), two = !!(kind & FLAG_TWO_BYTE);
        if ((uint8_t)kind != CELL_STRING_INLINE || len > room ||
            units + len > (room >> (two | wide)) || (len << two) > rd_u32(s + OFF_STR_INLINE_BYTE_LEN)) break;
        if (two && !wide) {
            for (uint32_t j = units; j != 0; --j) {
                uint16_t u = out[j - 1u];
                memcpy(out + (j - 1u) * 2u, &u, 2);
            }
            wide = 1u;
        }
        const uint8_t *src = s + OFF_STR_INLINE_DATA;
        if (wide && !two) {
            for (uint32_t j = 0; j < len; ++j) {
                uint16_t u = src[j];
                memcpy(out + (units + j) * 2u, &u, 2);
            }
        } else ibex_append_bytes(out + (units << wide), src, len << wide);
        units += len;
    }
    if (units != rd_u32(left + 4)) {
        uint32_t bytes = units << wide;
        uint32_t header[4] = {CELL_STRING_INLINE | (wide ? FLAG_TWO_BYTE : 0u), units, 0, bytes};
        memcpy(cage + off, header, sizeof header);
        vm->nursery_ptr = off + OFF_STR_INLINE_DATA + ((bytes + 7u) & ~7u);
        *result = PTAG_STRING | off;
    }
    return n;
}

/* @ref LLP 0004#captured-string-appends — no intermediate accumulator escapes
 * this run. Keep one new header for the whole prefix, leaving the old one intact. */
static uint32_t ibex_aot_append_inline_run(VmState *vm, uint8_t *cage,
    const uint8_t *slots, uint32_t count, uint64_t *result) {
    const uint8_t *left = cage + (uint32_t)*result;
    uint32_t meta = rd_u32(left), wide = (meta & FLAG_TWO_BYTE) != 0u;
    if ((meta & (0xffu | FLAG_EXTERNAL | FLAG_COW | FLAG_HOST_ARENA)) !=
        (CELL_STRING_EXT | FLAG_EXTERNAL) || !vm->str_append_base ||
        rd_u32(left + OFF_STR_EXT_EXT_ID) != vm->str_append_ext_id ||
        rd_u32(left + OFF_STR_EXT_EPT) != vm->str_append_ept_handle ||
        rd_u32(left + OFF_STR_EXT_BYTE_LEN) != vm->str_append_used ||
        vm->nursery_end < vm->nursery_ptr || vm->nursery_end - vm->nursery_ptr < 32u)
        return 0;
    uint32_t used = vm->str_append_used, units = rd_u32(left + OFF_HDR_EXTRA);
    if (used > vm->str_append_cap || units > 0x3fffffffu || used != (units << wide)) return 0;
    // No calls or collection can observe the unpublished bytes. An inline source
    // cannot alias the append buffer. Leave slices and widening to the normal path.
    uint32_t n = 0;
    if (!wide) {
        uint32_t cap = vm->str_append_cap < 0x3fffffffu ? vm->str_append_cap : 0x3fffffffu;
        n = ibex_append_latin1(cage, slots, count, vm->str_append_base, cap, &used);
        units = used;
    }
    for (; wide && n < count; ++n) {
        uint32_t sv = rd_u32(slots + n * 4u);
        if ((sv & STAG_MASK) != STAG_STRING) break;
        const uint8_t *s = cage + (sv & ~STAG_MASK);
        uint32_t kind = rd_u32(s), len = rd_u32(s + OFF_HDR_EXTRA);
        if ((kind & 0xffu) != CELL_STRING_INLINE || ((kind & FLAG_TWO_BYTE) && !wide) ||
            len > 0x3fffffffu - units || len > ((vm->str_append_cap - used) >> wide) ||
            (len << !!(kind & FLAG_TWO_BYTE)) > rd_u32(s + OFF_STR_INLINE_BYTE_LEN)) break;
        uint8_t *dst = vm->str_append_base + used;
        const uint8_t *src = s + OFF_STR_INLINE_DATA;
        if (wide && !(kind & FLAG_TWO_BYTE)) {
            for (uint32_t j = 0; j < len; ++j) {
                uint16_t unit = src[j];
                memcpy(dst + 2u * j, &unit, 2);
            }
        } else ibex_append_bytes(dst, src, len << wide);
        used += len << wide;
        units += len;
    }
    if (used != vm->str_append_used) {
        uint32_t off = vm->nursery_ptr;
        vm->nursery_ptr += 32u;
        uint64_t header[4] = {
            CELL_STRING_EXT | FLAG_EXTERNAL | (meta & FLAG_TWO_BYTE) | ((uint64_t)units << 32),
            (uint64_t)vm->str_append_ext_id << 32, vm->str_append_ept_handle, used
        };
        memcpy(cage + off, header, sizeof(header));
        vm->str_append_used = used;
        *result = PTAG_STRING | off;
    }
    return n;
}

static uint32_t ibex_aot_append_loop(VmState *vm, CallFrame *fp, uint8_t *cage,
    uint64_t receiver, const Pic4 *method, uint64_t array, uint64_t cursor,
    uint32_t skip, uint32_t budget, uint32_t sink, uint32_t upval, IbexAotFn entry) {
    if (vm->gc_stress || budget < 3u || (receiver & PTAG_MASK) != PTAG_OBJECT ||
        (array & PTAG_MASK) != PTAG_OBJECT || fp + 1 >= vm->frames_end ||
        vm->aot_depth >= IBEX_AOT_MAX_DEPTH ||
        (size_t)(vm->reg_stack_end - (fp->regs + fp->num_regs)) < vm->funcs[sink].num_regs)
        return 0;
    double index = u64_to_f64(cursor);
    if (!(index >= 0.0 && index <= 2147483647.0) || (double)(uint32_t)index != index)
        return 0;
    const uint8_t *source = cage + (uint32_t)array;
    uint32_t meta = rd_u32(source);
    if ((meta & (0xffff00ffu | FLAG_ARRAY_HAS_INDEX_PROPS)) != (CELL_ARRAY | (1u << 16)))
        return 0; /* PackedValues without overriding index descriptors. */
    uint32_t start = (uint32_t)index, length = rd_u32(source + OFF_HDR_EXTRA);
    uint32_t storage = rd_u32(source + OFF_ARR_STORAGE);
    if (!storage || length > INT32_MAX || length <= start + skip || cage[(uint32_t)receiver] != CELL_OBJECT) return 0;
    uint64_t method_value;
    if (!inline_pic_get_own_props(cage, (uint32_t)receiver, method, &method_value) ||
        (method_value & PTAG_MASK) != PTAG_OBJECT) return 0;
    const uint8_t *closure = cage + (uint32_t)method_value;
    if (*closure != CELL_CLOSURE || (rd_u32(closure) >> 16) <= upval ||
        rd_u32(closure + OFF_HDR_EXTRA) != sink || rd_u32(closure + OFF_CL_MOD_ID) != vm->cur_module_id ||
        !vm->funcs[sink].code || vm->funcs[sink].aot_fn != entry) return 0;
    uint32_t capture = rd_u32(closure + OFF_CL_UPVALS + 4u * upval);
    if ((capture & STAG_MASK) != STAG_CELL) return 0;
    capture &= ~STAG_MASK;
    if (!capture || cage[capture] != CELL_UPVAL_CELL) return 0;
    /* Take the ordinary store for a first old-to-young edge. A committed
     * prefix must never need a slow barrier before the caller advances. */
    if ((capture - vm->nursery_start) >= vm->nursery_size &&
        !(rd_u32(cage + capture) & FLAG_REMEMBERED)) return 0;
    uint32_t accumulator = rd_u32(cage + capture + OFF_UPVAL_VALUE);
    if ((accumulator & STAG_MASK) != STAG_STRING) return 0;

    uint32_t end = length - skip, initialized = rd_u32(cage + storage + OFF_SVA_LEN);
    if (end > initialized) end = initialized;
    uint32_t limit = (budget - 1u) / 2u;
    if (limit > 2048u) limit = 2048u;
    if (end > start + limit) end = start + limit;
    uint64_t result = unpack_sv(cage, accumulator);
    if (end <= start) return 0;
    const uint8_t *slots = cage + storage + OFF_SVA_SLOTS + (size_t)start * 4u;
    uint32_t i = start + (cage[(uint32_t)result] == CELL_STRING_INLINE
        ? ibex_aot_append_prefix(vm, cage, slots, end - start, &result)
        : ibex_aot_append_inline_run(vm, cage, slots, end - start, &result));
    while (i < end) {
        const uint8_t *slot = slots + (size_t)(i - start) * 4u;
        uint32_t value = rd_u32(slot);
        if ((value & STAG_MASK) != STAG_STRING ||
            !ibex_try_add_str_fast(vm, cage, result, unpack_sv(cage, value), &result)) break;
        ++i;
        /* @ref LLP 0037.000#110 — a scalar append can establish a new
         * external buffer when the first run filled the previous one. */
        uint32_t n = ibex_try_append_inline_run(vm, cage, result, slot + 4, &result, end - i);
        i += n;
    }
    if (i != start) {
        accumulator = (uint32_t)result | STAG_STRING;
        memcpy(cage + capture + OFF_UPVAL_VALUE, &accumulator, sizeof(accumulator));
        check_write_barrier(vm, cage, capture, accumulator);
    }
    return i - start;
}
#endif
