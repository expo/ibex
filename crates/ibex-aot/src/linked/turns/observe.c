/* @ref LLP 0037.000#107 — bounded, training-only backedge counters. The
 * verified image supplies the live-in list, never the recorded profile. */
typedef struct {
    uint32_t id, pc;
    IbexAotFn entry;
    const unsigned char *live;
    size_t n;
    uint64_t hits;
} Site;
static Site sites[] = {
    /* SITES */
};
#define SITE_COUNT (sizeof sites / sizeof sites[0])
static void observe(VmState *vm, CallFrame *fp, uint32_t pc) {
    size_t lo = 0, hi = SITE_COUNT;
    while (lo < hi) {
        size_t mid = lo + (hi - lo) / 2;
        Site *s = sites + mid;
        if (fp->fn_id < s->id || (fp->fn_id == s->id && pc < s->pc))
            hi = mid;
        else if (fp->fn_id > s->id || pc > s->pc)
            lo = mid + 1;
        else {
            static unsigned attempted;
            if (vm->funcs[s->id].aot_fn == s->entry && s->hits < UINT64_MAX &&
                ++s->hits == SAMPLE_AT && attempted < MAX_SAMPLES) {
                attempted++;
                collect(vm, fp, pc, s->live, s->n);
            }
            return;
        }
    }
}
__attribute__((constructor)) static void begin_profile(void) {
    fputs("ibex-turn-auto " IMAGE_HASH "\n", stderr);
}
__attribute__((destructor)) static void finish_profile(void) {
    for (size_t i = 0; i < SITE_COUNT; i++) {
        const Site *s = sites + i;
        if (s->hits)
            fprintf(stderr, "ibex-turn-hits %u:%u %llu\n", s->id, s->pc, (unsigned long long)s->hits);
    }
    fputs("ibex-turn-done " IMAGE_HASH "\n", stderr);
}
#ifndef IBEX_AOT_INLINE_TURNS
__attribute__((used)) const struct IbexTurn ibex_aot_turn = {.id = UINT32_MAX, .observe = observe};
#endif
