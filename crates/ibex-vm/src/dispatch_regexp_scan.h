/* @ref LLP 0003#2 — only complete scans have a known match and charge.
 * Return -1 on a bailout, 0 on a miss and 1 on a hit. Nothing is
 * published until the caller has accepted both the span and its cost. */
typedef struct { uint32_t index, end, scanned; } RegExpScan;

static inline int ibex_regexp_scan(
    const VmState *vm, const uint8_t *cage, const RegExpFastEntry *fe,
    uint32_t flags, uint64_t text, uint32_t start, RegExpScan *span
) {
    int whole = fe->kind == 4u;
    int literal = fe->kind == 3u && !(flags & 4u);
    if (whole) {
        if (start) return -1;
    } else if ((fe->kind != 1u && !literal) || !fe->flat_replace) return -1;
    const uint8_t *str = cage + (uint32_t)text;
    uint32_t meta = rd_u32(str), len, nbytes;
    const uint8_t *bytes;
    if ((meta & FLAG_TWO_BYTE) || !str_raw_view(vm, cage, str, meta, &bytes, &len, &nbytes)
        || len > 262144u || start > len) return -1;

    uint32_t pos = start;
    if (literal) {
        const uint8_t *p = len > start ? memchr(bytes + start, (int)fe->aux, len - start) : NULL;
        pos = p ? (uint32_t)(p - bytes) : len;
    } else {
        const uint32_t bail = whole ? fe->aux & 2u : fe->aux;
        for (; pos < len; ++pos) {
            uint8_t ch = bytes[pos];
            if (ch >= 128u && bail) return -1;
            uint64_t mask = ch < 64u ? fe->mask_lo : fe->mask_hi;
            int member = ch < 128u && ((mask >> (ch & 63u)) & 1u);
            if (member != whole) break;
        }
    }
    if (whole) {
        *span = (RegExpScan){0, pos, pos};
        return pos == len && pos >= (fe->aux & 1u);
    }
    uint32_t end = pos + (pos < len);
    *span = (RegExpScan){pos, end, end - start};
    return pos < len;
}

static inline void ibex_charge_regexp_scan(VmState *vm, RegExpScan span) {
    uint64_t cost = span.scanned < 32u ? 1u : span.scanned / 32u;
    vm->fuel_spent = vm->fuel_spent > UINT64_MAX - cost ? UINT64_MAX : vm->fuel_spent + cost;
}
