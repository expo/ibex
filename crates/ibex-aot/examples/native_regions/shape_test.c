// @ref LLP 0037.000.001#36-find-the-first-cached-shape — count instructions for a whole probe.
// Standalone on little-endian arm64 Clang. See §36 to generate lookup.c.
// The caller owns a fully initialized Pic4 for the duration of the probe.
// The only result is an index. The caller still has to validate the entry.
#include <arm_neon.h>
#include <inttypes.h>
#include <stddef.h>
#include <stdio.h>
#include <string.h>
#include "lookup.c"

typedef struct {
    uint32_t shape_id, aux_u32, slot, kind_epoch;
} PicEntry;
typedef struct __attribute__((aligned(64))) {
    PicEntry entries[4];
} Pic4;
_Static_assert(sizeof(Pic4) == 64 && sizeof(PicEntry) == 16 &&
    offsetof(PicEntry, shape_id) == 0, "four records with shape first");

// Keep one symbol per candidate, including the cost of producing its input.
#define PROBE __attribute__((noinline, used))
PROBE uint32_t scalar(const Pic4 *pic, uint32_t key) {
    const PicEntry *p = pic->entries;
    if (p[0].shape_id == key) return 0;
    if (p[1].shape_id == key) return 1;
    if (p[2].shape_id == key) return 2;
    return p[3].shape_id == key ? 3 : 4;
}

PROBE uint32_t model(const Pic4 *pic, uint32_t key) {
    uint32_t words[16];
    memcpy(words, pic, sizeof(words));
    return f_probe((S_u32){words, 16}, key);
}

static inline uint32_t index_of(uint32x4_t shapes, uint32_t key) {
    const uint32x4_t priority = {4, 3, 2, 1};
    uint32x4_t matches = vceqq_u32(shapes, vdupq_n_u32(key));
    return 4u - vmaxvq_u32(vandq_u32(matches, priority));
}

PROBE uint32_t contiguous(const uint32_t *keys, uint32_t key) {
    return index_of(vld1q_u32(keys), key);
}

PROBE uint32_t unzip(const Pic4 *pic, uint32_t key) {
    uint32_t words[16];
    memcpy(words, pic, sizeof(words));
    uint32x4_t ab = vuzp1q_u32(vld1q_u32(words), vld1q_u32(words + 4));
    uint32x4_t cd = vuzp1q_u32(vld1q_u32(words + 8), vld1q_u32(words + 12));
    return index_of(vuzp1q_u32(ab, cd), key);
}

static inline uint32_t copied(const Pic4 *pic, uint32_t key) {
    uint32_t words[16];
    memcpy(words, pic, sizeof(words));
    return index_of(vld4q_u32(words).val[0], key);
}

static inline uint32_t interleaved(const Pic4 *pic, uint32_t key) {
    // Clang's interleaved load reads the object as four groups of 16 bytes.
    const uint32_t *base = (const uint32_t *)(const void *)pic;
    return index_of(vld4q_u32(base).val[0], key);
}

PROBE uint32_t copy_all(const Pic4 *pic, uint32_t key) {
    return copied(pic, key);
}

PROBE uint32_t copy_after_miss(const Pic4 *pic, uint32_t key) {
    if (pic->entries[0].shape_id == key) return 0;
    return copied(pic, key);
}

PROBE uint32_t load_all(const Pic4 *pic, uint32_t key) {
    return interleaved(pic, key);
}

PROBE uint32_t load_after_miss(const Pic4 *pic, uint32_t key) {
    if (pic->entries[0].shape_id == key) return 0;
    return interleaved(pic, key);
}

static uint32_t next_word(void) {
    static uint32_t seed = 3701904;
    seed ^= seed << 13;
    seed ^= seed >> 17;
    seed ^= seed << 5;
    return seed;
}

int main(void) {
    const uint32_t edges[] = {0, 1, 0x80000000, 0xffffffff, 0x7fffffff, 0xffffff01};
    uint32_t words[24] = {0};
    uint32_t failed = 0;
    uint64_t count = 0, hits[5] = {0};
    for (unsigned n = 0; n < 24; n++) {
        if (n != 16 && door_probe(words, n, 0) != 4) failed |= 1;
    }
    for (unsigned r = 0; r < 65536; r++) {
        uint32_t key = r < sizeof(edges) / sizeof(edges[0]) ? edges[r] : next_word();
        for (unsigned mask = 0; mask < 16; mask++) {
            Pic4 p;
            uint32_t keys[4], first = 4;
            for (int j = 3; j >= 0; j--) {
                keys[j] = (mask & (1u << j)) ? key : key ^ (next_word() | 1u);
                if (mask & (1u << j)) first = j;
                PicEntry *e = &p.entries[j];
                e->shape_id = keys[j];
                e->aux_u32 = next_word();
                e->slot = next_word();
                e->kind_epoch = next_word();
            }
            memcpy(words, &p, sizeof(p));
            if (door_probe(words, 16, key) != first) failed |= 2;
            if (model(&p, key) != first) failed |= 4;
            if (contiguous(keys, key) != first) failed |= 8;
            if (scalar(&p, key) != first) failed |= 16;
            if (unzip(&p, key) != first) failed |= 32;
            if (copy_all(&p, key) != first) failed |= 64;
            if (copy_after_miss(&p, key) != first) failed |= 128;
            if (load_all(&p, key) != first) failed |= 256;
            if (load_after_miss(&p, key) != first) failed |= 512;
            hits[first]++;
            count++;
        }
    }
    if (failed) {
        fprintf(stderr, "failed checks 0x%x\n", failed);
        return 1;
    }
    printf("checked %" PRIu64 " chose %" PRIu64 " %" PRIu64 " %" PRIu64
           " %" PRIu64 " %" PRIu64 "\n", count, hits[0], hits[1], hits[2], hits[3], hits[4]);
    return 0;
}
