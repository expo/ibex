/* @ref LLP 0004#string-code-units — only the original, unbound native is replay-safe. */
static inline int ibex_aot_char_code_at(const VmState *vm, const uint8_t *cage,
    const Pic4 *pic, uint64_t string, uint64_t index, uint64_t *result) {
    if ((string & PTAG_MASK) != PTAG_STRING || index >= FIRST_TAG_BITS) return 0;
    uint64_t callee;
    if (!inline_pic_get_proto_synth(vm, cage, SYNTH_SHAPE_STRING, pic, &callee) ||
        (callee & PTAG_MASK) != PTAG_OBJECT) return 0;
    const uint8_t *fn = cage + (uint32_t)callee;
    if (fn[0] != CELL_NATIVE_FN || rd_u32(fn + 4) != BID_STRING_CHAR_CODE_AT ||
        rd_u32(fn + OFF_NF_BOUND_CAP)) return 0;

    const uint8_t *cell = cage + (uint32_t)string, *data;
    uint32_t meta = rd_u32(cell), units, bytes;
    if (!str_raw_view(vm, cage, cell, meta, &data, &units, &bytes)) return 0;
    double pos = u64_to_f64(index);
    if (!(pos >= 0.0 && pos < (double)units)) return 0;
    uint32_t i = (uint32_t)pos;
    uint16_t code;
    if (meta & FLAG_TWO_BYTE) memcpy(&code, data + (size_t)i * 2u, 2);
    else code = data[i];
    *result = f64_to_u64((double)code);
    return 1;
}
