#include <stdio.h>
#include <stdlib.h>
#ifndef LOG_CAP
#define LOG_CAP 256
#endif
#ifdef TURN_TRACE
static unsigned long starts, turns, undos, finishes, reused;
#define COUNT(x) (++(x))

__attribute__((destructor)) static void dump(void) {
    fprintf(stderr, "ibex-turn visits=%lu commits=%lu rollbacks=%lu finishes=%lu reused=%lu\n", starts, turns, undos, finishes, reused);
}
#else
#define COUNT(x) ((void)0)

#endif
#define PRE(c)                                                                                         \
    do {                                                                                               \
        if (__builtin_expect(!(c), 0)) {                                                               \
            return budget;                                                                             \
        }                                                                                              \
    } while (0)
#define TRY(c)                                                                                         \
    do {                                                                                               \
        if (__builtin_expect(!(c), 0)) {                                                               \
            return 0;                                                                                  \
        }                                                                                              \
    } while (0)
#define INLINE static inline __attribute__((always_inline))
#define SMALL(i) ((uint32_t)(i) + 0x10000000u < 0x20000000u)
#define ASINT(d)                                                                                       \
    ((d) >= -268435456. && (d) < 268435456. && (d) == (int32_t)(d) && ((d) != 0 || !signbit(d)))
typedef struct {
    uint8_t *p;
    uint32_t n, ab;
} View;
typedef struct {
    uint8_t *ptr;
    uint32_t old;
} Undo;
#include "ibex_turn_guards.h"
static int check_view(const VmState *vm, uint64_t value, unsigned type, View *v) {
    if (!obj(value))
        return 0;
    const uint8_t *c = vm->cage_base, *t = c + (uint32_t)value;
    uint32_t meta = word(t);
    if ((uint8_t)meta != CELL_TYPED_ARRAY || (meta >> 16) != type)
        return 0;
    if (meta & (FLAG_TA_AUTO_LEN | FLAG_TA_CUSTOM_PROTO) || word(t + OFF_TA_PROPS))
        return 0;
    uint32_t ab = word(t + OFF_TA_BUFFER);
    if (!ab || (word(c + ab) & (255u | FLAG_AB_RESIZABLE | FLAG_AB_SHARED)) != CELL_ARRAY_BUFFER)
        return 0;
    if (word(c + ab + OFF_AB_EPT) != word(t + OFF_TA_EPT))
        return 0;
    uint32_t avail, len = word(t + OFF_HDR_EXTRA);
    uint8_t *p;
    if (!ept_resolve_typed_array_rw(vm, t, &p, &avail))
        return 0;
    unsigned shift = type == 8 ? 3 : 2;
    if ((word(t + OFF_TA_BYTE_OFFSET) & ((1u << shift) - 1)) || len > (avail >> shift) ||
        (len << shift) != word(t + OFF_TA_BYTE_LEN) || len >= 0x10000000u)
        return 0;
    *v = (View){p, len, ab};
    return 1;
}
static uint8_t *slot(uint8_t *o, const Pic4 *pic) {
    if (!pic)
        return NULL;
    uint32_t shape = word(o + 4), cap = word(o) >> 16;
    for (int i = 0; i < 4; i++) {
        const PicEntry *e = &pic->entries[i];
        if (e->shape_id == shape && (uint8_t)e->kind_epoch == PIC_OWN_INLINE && e->slot < cap)
            return o + OFF_OBJ_SLOTS + 4 * e->slot;
    }
    return NULL;
}
