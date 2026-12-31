/* @ref LLP 0003#2 — an exec miss and a replacement miss can have
 * different charges even with the same pattern and input. */
static inline __attribute__((always_inline)) int native_regexp(
    VmState *vm, uint8_t *cage, uint32_t bid, uint64_t slow_this,
    const uint64_t *args, uint32_t argc, uint64_t *out
) {
    if (bid == BID_STRING_REPLACE && argc >= 2u
        && (slow_this & PTAG_MASK) == PTAG_STRING
        && (args[0] & PTAG_MASK) == PTAG_STRING
        && (args[1] & PTAG_MASK) == PTAG_STRING) {
        return ibex_try_str_replace_str_fast(vm, cage, slow_this, args[0], args[1], out);
    }
    if (vm->fuel_remaining_u64 != UINT64_MAX || !argc) return 0;
    int replace = bid == BID_STRING_REPLACE;
    uint64_t rx = replace ? args[0] : slow_this;
    uint64_t text = replace ? slow_this : args[0];
    if ((rx & PTAG_MASK) != PTAG_OBJECT || (text & PTAG_MASK) != PTAG_STRING) return 0;
    uint8_t *re = cage + (uint32_t)rx;
    if (re[0] != CELL_REGEXP || rd_u32(re + 8) != vm->regexp_proto || rd_u32(re + 24)) return 0;
    uint32_t id = rd_u32(re + 4), flags = rd_u32(re + 16), last = rd_u32(re + 20);
    if (id >= vm->num_regexp_fast || (rd_u32(re) & FLAG_FROZEN)) return 0;
    const RegExpFastEntry *fe = &vm->regexp_fast[id];
    int global = flags & 1u;
    /* @ref LLP 0003#2 — a global replacement resets lastIndex before coercion. */
    if (!(replace && global) && (last & 7u) != STAG_SMI) return 0;
    if (bid == BID_REGEXP_EXEC) {
        RegExpScan span;
        int hit = ibex_regexp_scan(vm, cage, fe, flags, text, (flags & 33u) && (int32_t)last > 0 ? last >> 3 : 0u, 0, &span);
        if (hit == 0) {
            ibex_charge_regexp_scan(vm, span);
            if (flags & 33u) {
                uint32_t zero = STAG_SMI;
                memcpy(re + 20, &zero, sizeof(zero));
            }
            *out = ETAG_NULL;
            return 1;
        }
        if (hit > 0 && fe->kind != 19u) return 0;
    }
    if (flags & 32u) return 0;
    int class_scan = fe->kind == 1u || fe->kind == 6u || fe->kind == 7u;
    if (replace) {
        if (argc < 2u || vm->regexp_replace_valid_epoch != vm->proto_epoch || !fe->flat_replace) return 0;
        /* @ref LLP 0007.020#2.6 — even a miss with two-byte replacement
         * text uses the generic matcher and its own charge in Rust. */
        uint64_t value = args[1];
        if ((value & PTAG_MASK) == PTAG_STRING) {
            if (rd_u32(cage + (uint32_t)value) & FLAG_TWO_BYTE) return 0;
        } else if ((value & PTAG_MASK) == PTAG_OBJECT) {
            uint8_t kind = cage[(uint32_t)value];
            if (kind != CELL_CLOSURE && kind != CELL_NATIVE_FN) return 0;
        } else return 0;
    } else if (bid != BID_REGEXP_EXEC || (global ? fe->kind != 19u : !class_scan || !fe->flat_replace)) {
        return 0;
    }
    const uint8_t *str = cage + (uint32_t)text;
    uint32_t meta = rd_u32(str), len, nbytes;
    const uint8_t *bytes;
    if ((meta & FLAG_TWO_BYTE) || !str_raw_view(vm, cage, str, meta, &bytes, &len, &nbytes)
        || len > 65536u) return 0;
    if (!replace && global)
        return ibex_try_regexp_attrs_exec_fast(vm, cage, re, (uint32_t)text, bytes, len, last, out);

    if (fe->kind == 21u && !global && len <= 128u) {
        if (!ibex_try_replace_ascii_suffix(vm, cage, fe, text, bytes, len, args[1], out)) return 0;
    } else {
        if (class_scan) {
            for (uint32_t i = 0; i < len; ++i) {
                uint8_t ch = bytes[i];
                if (ch >= 128u) {
                    if (fe->aux) return 0;
                } else {
                    uint64_t mask = ch < 64u ? fe->mask_lo : fe->mask_hi;
                    if ((mask >> (ch & 63u)) & 1u) return 0;
                }
            }
        } else if (fe->kind == 3u || fe->kind == 5u || fe->kind == 21u) {
            if (len && memchr(bytes, (uint8_t)fe->aux, len)) return 0;
        } else return 0;
        if (global) {
            uint32_t zero = STAG_SMI;
            memcpy(re + 20, &zero, sizeof(zero));
        }
        *out = replace ? text : ETAG_NULL;
    }
    /* @ref LLP 0007.018#2.4 — charge only once, on commit. */
    uint64_t cost = replace ? len : len / 32u;
    if (!cost) cost = 1;
    vm->fuel_spent = vm->fuel_spent > UINT64_MAX - cost ? UINT64_MAX : vm->fuel_spent + cost;
    return 1;
}

#if defined(IBEX_JIT) || defined(IBEX_ARM64_INTERP_FAST_PATHS)
int ibex_direct_exec(VmState *vm, uint8_t *cage, uint64_t receiver, const uint64_t *args, uint64_t *out) {
    check_native_args(vm, cage, out);
    return native_regexp(vm, cage, BID_REGEXP_EXEC, receiver, args, 1, out);
}

int ibex_direct_replace(VmState *vm, uint8_t *cage, uint64_t receiver, const uint64_t *args, uint64_t *out) {
    check_native_args(vm, cage, out);
    return native_regexp(vm, cage, BID_STRING_REPLACE, receiver, args, 2, out);
}
#endif
