// @ref LLP 0037.000.001#30-keep-live-arm64-operands — price the loads around the Laser S code.
// Standalone examples for inspection on arm64. Build body.c as in §30.
// All operands come from the same live heap snapshot. No side effects,
// allocation or collection may intervene between preparation and use.
#include "body.c"

static inline uint32_t load_small(const uint8_t *p) {
    uint32_t word;
    memcpy(&word, p, sizeof(word));
    return word;
}

static inline uint64_t load_header(const uint8_t *p) {
    uint64_t word;
    memcpy(&word, p, sizeof(word));
    return word;
}

// @ref LLP 0037.000.001#28-pack-an-own-field-guard — pass limit_field(field_descriptor(...)).
// The token is reference(receiver). A hole and a miss both need the normal lookup.
uint32_t region_field(const uint8_t *cage, uint32_t token, const uint64_t *key) {
    if (__builtin_expect(token & 1, 0)) return 7;
    const uint8_t *object = cage + token;
    uint32_t slot = f_small_location(load_header(object), *key);
    if (__builtin_expect(!slot, 0)) return 7;
    return load_small(object + 12 + 4 * (size_t)slot);
}

// The producer checked the receiver, storage and numeric index conversion.
// A range check is still necessary on each use of the prepared word span.
uint32_t region_index(const uint8_t *cage, uint64_t words, uint32_t index) {
    uint32_t at = f_word_index(words, index);
    if (__builtin_expect(!at, 0)) return 7;
    return load_small(cage + 4 * (size_t)at);
}

// Keep flags and argc in the input for replay against an ordinary entry.
typedef struct {
    uint64_t closure, key;
    uint32_t prediction, fuel, frames, room, required, flags, argc, token;
} Offer;
typedef struct { uint64_t closure, metadata; } Pending;
// Keep the grant in bits 0..31 of the second result register and the
// successful entry bit in bit 32. Zero ticks left is a valid success.
typedef struct { uint64_t result, status; } Outcome;

// A test body costing one more tick. Force both stores to be observable.
__attribute__((noinline, visibility("hidden"))) Outcome region_identity(const Pending *saved, uint32_t left) {
    __asm__ volatile("" : : "r"(saved) : "memory");
    return (Outcome){ saved->closure, UINT64_C(0x100000000) | (left - 1) };
}

// The caller holds the root, a matching reference(closure), and call_key
// for a ready function. required = max(argc, registers) fits in 16 bits.
// Keep the original frame and fuel untouched on denial. The marker bits
// identify this model's fixed continuation. No JavaScript body runs here.
Outcome region_call(const uint8_t *cage, const Offer *q, Pending *saved) {
    if (__builtin_expect(q->token & 1, 0)) goto miss;
    const uint8_t *closure = cage + q->token;
    uint64_t head = load_header(closure);
    if (__builtin_expect((uint8_t)head != 8, 0)) goto miss;
    uint32_t left = f_call_grant(head, load_small(closure + 20), q->key,
                                 q->fuel, q->frames, q->room, q->required);
    if (__builtin_expect(!left, 0)) goto miss;
    uint64_t metadata = (q->prediction - 1) | ((uint64_t)q->required << 32)
                        | UINT64_C(0x0402000000000000);
    *saved = (Pending){ q->closure, metadata };
    return region_identity(saved, left);
miss:
    return (Outcome){ 0, q->fuel };
}

// @ref LLP 0037.000.001#29-test-an-arm64-array-prefix — use complete groups only.
// Requires the checked block from dense.lsrr. A refusal at build time must
// not give us a scalar binary that we later price as a vector experiment.
uint32_t region_prefix(uint32_t *words, uint32_t count) {
    uint32_t i = 0;
    if (count >= 8) {
        uint64_t left = count / 8;
        uint32_t result = 0;
        uint32_t status = asm_loop_dense_prefix(0, &left, words, count, &result);
        if (status == 1) return result;
        if (status == 0) i = (count / 8 - (uint32_t)left) * 8;
    }
    for (; i < count; ++i) if (words[i] == 7) return i;
    return count;
}
