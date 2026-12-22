/* @ref LLP 0037.000#103 — record kinds only. No values or runtime pointers
 * cross into compilation. Every record can be wrong without granting a proof. */
static unsigned samples;
static void sample(VmState *vm, CallFrame *fp, uint64_t v, char src, unsigned owner, unsigned idx,
                   unsigned depth) {
    if (depth > 3 || ++samples > 4096)
        return;
    char kind[24];
    uint8_t *o = NULL;
    if (v < FIRST_TAG_BITS) {
        double d = u64_to_f64(v);
        strcpy(kind, ASINT(d) ? "I" : "D");
    }
#ifdef TURN_BUFFERS
    else if (v == ETAG_UNDEFINED && src == 'r')
        strcpy(kind, "U");
#endif
    else if (v == fp->this_val)
        strcpy(kind, "O");
    else if (obj(v)) {
        o = vm->cage_base + (uint32_t)v;
        if (*o == CELL_TYPED_ARRAY) {
            unsigned k = word(o) >> 16;
            if (k != 5 && k != 6 && k != 8)
                return;
            snprintf(kind, sizeof kind, "V%u", k);
#ifdef TURN_RECORDS
        } else if (*o == CELL_ARRAY) {
            strcpy(kind, "A");
        } else if (*o == CELL_OBJECT) {
            strcpy(kind, "R");
#endif
#ifdef TURN_BRANCHES
        } else if (native(vm, v, BID_MATH_POW)) {
            strcpy(kind, "P");
#endif
        } else if (*o == CELL_CLOSURE && word(o + 4) < vm->num_funcs && clo(vm, v, word(o + 4))) {
            snprintf(kind, sizeof kind, "F%u", word(o + 4));
        } else
            return;
    } else
        return;
    fprintf(stderr, "ibex-turn %u %c %u %s\n", owner, src, idx, kind);
    if (o && *o == CELL_CLOSURE) {
        for (unsigned i = 0; i < (word(o) >> 16) && i < 32; i++)
            sample(vm, fp, unpack_sv(vm->cage_base, word(o + OFF_CL_UPVALS + 4 * i)), 'u', word(o + 4),
                   i, depth + 1);
    }
}
static void collect(VmState *vm, CallFrame *fp, unsigned pc, const unsigned char *live, size_t n) {
    if (!ibex_turn_matches(vm, ibex_ssa_ibc, IMAGE_LEN, fp->fn_id))
        return;
    uint8_t *c = vm->cage_base;
    uint8_t *o = obj(fp->this_val) ? c + (uint32_t)fp->this_val : NULL;
    int receiver = o && *o == CELL_OBJECT && word(o + 4);
#ifndef TURN_INDEXES
    if (!receiver)
        return;
#endif
    samples = 0;
    fprintf(stderr, "ibex-turn " IMAGE_HASH " %u:%u\n", fp->fn_id, pc);
    for (size_t i = 0; i < n; i++)
        sample(vm, fp, fp->regs[live[i]], 'r', fp->fn_id, live[i], 0);
    for (unsigned j = 0; receiver && j < vm->num_funcs && samples < 4096; j++) {
        const FuncExecMeta *m = vm->funcs + j;
        if (!m->ics || !m->code)
            continue;
        for (unsigned i = 0; i < m->num_ics; i++) {
            uint64_t value;
            if (inline_pic_get_own_props(c, (uint32_t)fp->this_val, m->ics + i, &value) ||
                inline_pic_get_obj(vm, c, fp->this_val, m->ics + i, &value))
                sample(vm, fp, value, 'i', j, i, 0);
        }
    }
    fputs("ibex-turn end\n", stderr);
}
