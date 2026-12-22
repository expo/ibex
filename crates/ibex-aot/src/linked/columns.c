/* @ref LLP 0037.000#183 — the running minimum starts as a matrix byte.
 * The raw edit cost can be 256. Compare it before truncating to the
 * byte that supplies the next insertion. The preceding row ends before
 * the first store, even at maximum width. */
IBEX_ALWAYS_INLINE unsigned ib4_columns(uint8_t *data, uint32_t row, uint32_t above,
        const uint8_t *query, unsigned ch, uint32_t first, uint32_t count, unsigned best) {
    unsigned left = data[row + first], diagonal = data[above + first];
    for (unsigned j = 0; j < count; ++j) {
        unsigned i = first + j;
        unsigned upper = data[above + i + 1u];
        unsigned replace = diagonal + (ch != query[i]);
        unsigned cost = (left < upper ? left : upper) + 1u;
        if (replace < cost) cost = replace;
        if (cost < best) best = cost;
        left = (uint8_t)cost;
        data[row + i + 1u] = (uint8_t)cost;
        diagonal = upper;
    }
    return best;
}
