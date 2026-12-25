/* @ref LLP 0003#2 — only complete scans have a known match and charge.
 * Return -1 on a bailout, 0 on a miss and 1 on a hit. Nothing is
 * published until the caller has accepted both the span and its cost. */
typedef struct { uint32_t index, end, scanned; } RegExpScan;

/* One pass over a table of `regexp_automaton.rs`, which describes it. The index holds when the length of a match is known. */
static inline int ibex_regexp_table(
    const uint16_t *table, const uint8_t *bytes, uint32_t len, uint32_t start, RegExpScan *span
) {
    uint32_t row = start == 0u ? 0u : table[129], end = len - start > 256u ? start + 256u : len, pos = start;
    if (row == 0xffffu) return -1;
    for (; pos < end; ++pos)
        if ((row = table[132u + row + ((const uint8_t *)table)[bytes[pos]]]) >= 0xfffeu) break;
    if (row < 0xfffeu) {
        if (pos < len) return -1;
        row = table[132u + row + table[128] - 1u];
    }
    *span = (RegExpScan){pos - table[130], pos, pos - start};
    return row == 0xffffu;
}

/* With `exact` a hit must tell where it is. */
static inline int ibex_regexp_scan(
    const VmState *vm, const uint8_t *cage, const RegExpFastEntry *fe,
    uint32_t flags, uint64_t text, uint32_t start, int exact, RegExpScan *span
) {
    int whole = fe->kind == 4u;
    int literal = fe->kind == 3u && !(flags & 4u);
    int alone = !(flags & 32u) && (whole ? start == 0u : (fe->kind == 1u || literal) && fe->flat_replace);
    const uint16_t *table = alone ? NULL : *fe->automaton;
    if (!alone && !table) return -1;
    const uint8_t *str = cage + (uint32_t)text;
    uint32_t meta = rd_u32(str), len, nbytes;
    const uint8_t *bytes;
    if ((meta & FLAG_TWO_BYTE) || !str_raw_view(vm, cage, str, meta, &bytes, &len, &nbytes)
        || len > 262144u || start > len) return -1;
    if (!alone) {
        int hit = ibex_regexp_table(table, bytes, len, start, span);
        return hit > 0 && exact && table[130] == 0xffffu ? -1 : hit;
    }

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

/* Keep in sync with record_regexp_ctor_cache. GC may clear individual ways.
 * @ref LLP 0003#2-pure-rust-regexp-engine-cratesibex-vmsrcregexprs — 4-way set-associative regexp_ctor_cache */
static inline const RegExpCtorEntry *regexp_ctor_lookup(const VmState *vm, uint32_t pat, uint32_t flg) {
    uint32_t hash = ((pat >> 3) * 2654435761u) ^ ((flg >> 3) * 2246822519u);
    const RegExpCtorEntry *group = vm->regexp_ctor_cache + ((hash >> 24) & 252u);
    for (unsigned i = 0; i < 4; ++i) {
        if (group[i].pat_str == pat && group[i].flags_str == flg) return &group[i];
    }
    return NULL;
}
