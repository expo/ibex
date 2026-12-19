/* @ref LLP 0024#33-static-whole-program-aot — use native links for one
 * non-allocating call tree. Only ng_commit writes into the JS heap. */
typedef struct {
    uint32_t off, cls, count, tag;
    uintptr_t field[NG_FIELDS];
} NgNode;
typedef struct {
    uint32_t off, storage, length, used, writable;
    uintptr_t elem[64];
} NgArray;
typedef struct {
    NgNode nodes[64];
    NgArray arrays[16];
    uint32_t count, narr;
} NgGraph;
typedef struct { uintptr_t v; uint32_t left; } NgResult;
#define NG_FAIL ((NgResult){0,0})
#define NG_CHECK(test) do { if (__builtin_expect(!(test),0)) goto fail_; } while (0)

/* All native links are aligned. Immediates retain their nonzero tags.
 * A null link uses zero. Both record layouts start with the JS offset. */
static inline uint32_t ng_slot(uintptr_t v) {
    return !v ? SV_NULL : (v & 7u) ? (uint32_t)v : rd_u32((const uint8_t *)v);
}
static NgNode *ng_node(NgGraph *g, uint32_t off) {
    for (unsigned j = 0; j < g->count; j++)
        if (g->nodes[j].off == off) return &g->nodes[j];
    return NULL;
}
static NgArray *ng_array(NgGraph *g, const uint8_t *cage, uint32_t off, int writable) {
    for (unsigned j = 0; j < g->narr; j++)
        if (g->arrays[j].off == off) return &g->arrays[j];
    if (g->narr == 16) return NULL;
    NgArray *a = &g->arrays[g->narr++];
    a->off = off;
    a->storage = rd_u32(cage + off + 12);
    a->length = rd_u32(cage + off + 4);
    a->used = rd_u32(cage + a->storage + 8);
    if (a->length > 64 || a->used > a->length) return NULL;
    a->writable = writable;
    for (unsigned j = 0; j < a->used; j++) {
        uint32_t v = rd_u32(cage + a->storage + 16 + 4*j);
        if (writable) a->elem[j] = v;
        else if (v == SV_NULL) a->elem[j] = 0;
        else {
            NgNode *n = ng_node(g, v);
            if (!n) return NULL;
            a->elem[j] = (uintptr_t)n;
        }
    }
    for (unsigned j = a->used; j < a->length; j++) a->elem[j] = SV_EMPTY;
    return a;
}
static int ng_import(NgGraph *g, const uint8_t *cage, const NgRefs *refs) {
    if (_Alignof(NgNode) < 8 || _Alignof(NgArray) < 8) return 0;
    g->count = refs->count;
    g->narr = 0;
    for (unsigned i = 0; i < g->count; i++) {
        g->nodes[i].off = refs->off[i];
        g->nodes[i].cls = refs->cls[i];
    }
    for (unsigned i = 0; i < g->count; i++) {
        NgNode *o = g->nodes + i;
        unsigned base = ty_fo[o->cls];
        o->count = ty_fo[o->cls+1] - base;
        if (o->count > NG_FIELDS) return 0;
        for (unsigned k = 0; k < o->count; k++) {
            uint32_t v = rd_u32(cage + o->off + OFF_OBJ_SLOTS + 4*k);
            unsigned kind = ty_fspec[base+k].kind;
            uintptr_t x;
            if (v == SV_NULL) x = 0;
            else if (kind >= 2 && kind <= 4) {
                NgNode *n = ng_node(g, v);
                if (!n) return 0;
                if (kind == 4) o->tag = n->cls;
                x = (uintptr_t)n;
            } else if (kind == 5 || kind == 6) {
                x = (uintptr_t)ng_array(g, cage, v, kind == 6);
                if (!x) return 0;
            } else {
                if ((v & 7u) != STAG_SMI && v != SV_TRUE && v != SV_FALSE && v != SV_UNDEFINED) return 0;
                x = v;
            }
            o->field[k] = x;
        }
    }
    return 1;
}
static void ng_commit(uint8_t *cage, const NgGraph *g) {
    for (unsigned i = 0; i < g->count; i++) {
        const NgNode *o = g->nodes + i;
        for (unsigned k = 0; k < o->count; k++) {
            uint32_t v = ng_slot(o->field[k]);
            memcpy(cage + o->off + OFF_OBJ_SLOTS + 4*k, &v, 4);
        }
    }
    for (unsigned i = 0; i < g->narr; i++) {
        const NgArray *a = g->arrays + i;
        if (!a->writable) continue;
        memcpy(cage + a->storage + 8, &a->used, 4);
        for (unsigned j = 0; j < a->used; j++) {
            uint32_t v = (uint32_t)a->elem[j];
            memcpy(cage + a->storage + 16 + 4*j, &v, 4);
        }
    }
}
