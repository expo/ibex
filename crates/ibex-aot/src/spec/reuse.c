/* @ref LLP 0033#7-reusing-recursive-scalar-results — validate the observed graph before
 * reusing a recursive call. Nothing persistent is a pointer into the VM.
 * The order of calls selects a candidate only. Keys compare bit for bit. */
enum { SR_ROOT, SR_GET, SR_OWN, SR_PATH, SR_IMPLICIT, SR_INDEX, SR_LENGTH, SR_COUNT, SR_INSTANCE };
enum { SR_EDGES = 512, SR_NODES = 256, SR_SLOTS = 512, SR_WORDS = 40, SR_OUT = 5 };
typedef struct {
    uint64_t value;
    uint32_t key, fid;
    uint16_t src, dst;
    uint8_t op, status, kind;
} SrRead;
typedef struct {
    uint64_t key[SR_WORDS], result[SR_OUT];
    uint32_t cost;
} SrCall;
typedef struct {
    uint32_t root, count, edges, failures, skip;
    SrRead reads[SR_EDGES];
    SrCall calls[SR_SLOTS];
} SrTable;
static _Thread_local SrTable sr_table;
/* The inverse map and offsets live only for this invocation. */
typedef struct SrRun {
    SrTable *table;
    uint32_t off[SR_NODES + 1], nodes, pos;
    uint16_t ids[2 * SR_NODES], seen[2 * SR_EDGES];
    int recording;
} SrRun;

static inline uint32_t sr_id(SrRun *r, uint32_t off, int add) {
    unsigned i = (off >> 3) & (2 * SR_NODES - 1);
    while (r->ids[i]) {
        if (r->off[r->ids[i]] == off) return r->ids[i];
        i = (i + 1) & (2 * SR_NODES - 1);
    }
    if (!add || r->nodes == SR_NODES) return 0;
    r->off[++r->nodes] = off;
    return r->ids[i] = r->nodes;
}

static int sr_value(SpecCx *cx, SrRead *e, uint64_t v) {
    SrRun *r = cx->reuse;
    uint32_t dst = 0, kind = 0, fid = 0;
    if ((v & PTAG_MASK) == PTAG_OBJECT) {
        uint32_t off = (uint32_t)v;
        if (!off || !(dst = sr_id(r, off, 1))) return 0;
        kind = cx->cage[off];
        if (kind == CELL_CLOSURE) {
            fid = spec_fid(cx, v);
            if (fid == UINT32_MAX) return 0;
        } else if (kind == CELL_NATIVE_FN) fid = spec_bid(cx, v);
        else if (kind != CELL_OBJECT && kind != CELL_ARRAY) return 0;
        if (kind == CELL_OBJECT) {
            uint32_t proto;
            memcpy(&proto, cx->cage + off + 12, 4);
            if (proto && !(fid = sr_id(r, proto, 1))) return 0;
        }
        v = PTAG_OBJECT;
    } else if ((v & PTAG_MASK) == PTAG_STRING) {
        const uint8_t *s = cx->cage + (uint32_t)v, *data;
        uint32_t len, n, meta;
        memcpy(&meta, s, 4);
        if (!str_raw_view(cx->vm, cx->cage, s, meta, &data, &len, &n) || n > 8) return 0;
        v = 0;
        if (n) memcpy(&v, data, n);
        kind = CELL_STRING_INLINE;
        fid = len | ((meta & FLAG_TWO_BYTE) ? 0x80000000u : 0);
    } else if (v >= FIRST_TAG_BITS && v != ETAG_TRUE && v != ETAG_FALSE && v != ETAG_UNDEFINED && v != ETAG_NULL) return 0;
    if (r->recording) {
        e->value = v; e->dst = dst; e->kind = kind; e->fid = fid;
        return 1;
    }
    return v == e->value && dst == e->dst && e->kind == kind && e->fid == fid;
}

/* Log the first read of each immutable edge, before snapshot conversion
 * and outside the shadow of deferred stores. */
static __attribute__((noinline)) void sr_read(SpecCx *cx, unsigned op, uint64_t obj, uint32_t key, int status, uint64_t val) {
    SrRun *r = cx->reuse;
    if (!r || !r->recording) return;
    uint32_t src = op == SR_ROOT ? 0 : sr_id(r, (uint32_t)obj, 0);
    if (!status || (op != SR_ROOT && (!src || (obj & PTAG_MASK) != PTAG_OBJECT))) goto reject;
    unsigned h = ((src * 253u) ^ (key * 67u) ^ (op * 109u)) & (2 * SR_EDGES - 1);
    while (r->seen[h]) {
        SrRead *e = &r->table->reads[r->seen[h] - 1];
        if (e->op == op && e->src == src && e->key == key) return;
        h = (h + 1) & (2 * SR_EDGES - 1);
    }
    if (r->table->edges == SR_EDGES) goto reject;
    SrRead *e = &r->table->reads[r->table->edges++];
    *e = (SrRead){.src=src, .key=key, .op=op, .status=status};
    r->seen[h] = r->table->edges;
    if (sr_value(cx, e, val)) return;
reject:
    cx->reuse = NULL;
}

/* Only the VM's ordinary @@hasInstance cache certifies this read. Recheck
 * the actual data slot too: a value replacement need not change shape. */
static int sr_instance(SpecCx *cx, uint64_t f, uint64_t *v) {
    if ((f & PTAG_MASK) != PTAG_OBJECT) return 0;
    const uint8_t *cl = cx->cage + (uint32_t)f;
    if ((*cl != CELL_CLOSURE && *cl != CELL_NATIVE_FN) || rd_u32(cl+OFF_CL_PROTO) != cx->vm->function_proto) return 0;
    uint32_t props = rd_u32(cl+OFF_CL_PROPS);
    if (!props) return 0;
    const uint8_t *p = cx->cage + props;
    unsigned shape = rd_u32(p+OFF_HDR_EXTRA);
    const InstanceOfEntry *e = instanceof_entry(cx->vm,shape);
    if (*p != CELL_OBJECT || !shape || e->rhs_props_shape != shape || e->proto_epoch != cx->vm->proto_epoch ||
        e->proto_slot >= (rd_u32(p)>>16)) return 0;
    uint32_t proto = rd_u32(p+OFF_OBJ_SLOTS + 4u*e->proto_slot);
    if (!proto || (proto & STAG_MASK) != STAG_OBJECT) return 0;
    *v = PTAG_OBJECT | proto;
    return 1;
}

static int sr_validate(SpecCx *cx, const uint64_t *roots) {
    SrRun *r = cx->reuse;
    for (unsigned i = 0; i < r->table->edges; ++i) {
        SrRead *e = &r->table->reads[i];
        uint64_t obj = PTAG_OBJECT | r->off[e->src], val = ETAG_UNDEFINED;
        uint32_t k = e->key;
        int ok = 1;
        switch (e->op) {
        case SR_ROOT: val = roots[k]; break;
        case SR_INSTANCE: ok = sr_instance(cx,obj,&val); break;
        case SR_COUNT: val = ibex_spec_own_count(cx->vm, obj); break;
        case SR_LENGTH: {
            double length;
            if (!spec_length(cx, obj, &length)) return 0;
            val = f64_to_u64(length);
            break;
        }
        case SR_INDEX: ok = spec_get_idx(cx, obj, (double)k, &val); break;
        case SR_PATH: case SR_IMPLICIT: {
            Pic4 scratch[2] = {0};
            ok = spec_get_path(cx, obj, k, scratch, e->op == SR_IMPLICIT, &val);
            break;
        }
        default: {
            Pic4 scratch = {0};
            ok = spec_probe(cx, obj, k, &scratch, e->op == SR_OWN, &val);
            if (e->op == SR_GET) ok = !!ok;
            break;
        }
        }
        if (!ok || ok != e->status || !sr_value(cx, e, val)) return 0;
    }
    return 1;
}

/* Repeated invalidations should pay the observation cost only occasionally.
 * This affects eligibility alone, never the region's ordinary execution. */
static void sr_forget(SrTable *t) {
    t->count = 0;
    if (++t->failures >= 2) {
        t->skip = 32;
        t->failures = 0;
    }
}

static void sr_begin(SpecCx *cx, SrRun *r, unsigned root, const uint64_t *roots, unsigned n) {
    SrTable *t = &sr_table;
    if (t->skip) { --t->skip; return; }
    cx->reuse = r; r->table = t;
    if (t->root == root && t->count) {
        if (sr_validate(cx, roots)) return;
        sr_forget(t);
        if (t->skip) { cx->reuse = NULL; return; }
        r->nodes = 0;
        memset(r->ids, 0, sizeof r->ids);
    }
    t->count = t->edges = 0;
    t->root = root; r->recording = 1;
    for (unsigned i = 0; i < n; ++i) sr_read(cx, SR_ROOT, 0, i, 1, roots[i]);
}

static inline uint64_t sr_key(SpecCx *cx, uint64_t v, int *valid) {
    if (v < FIRST_TAG_BITS || v == ETAG_TRUE || v == ETAG_FALSE || v == ETAG_UNDEFINED || v == ETAG_NULL) return v;
    v = spec_canon(cx, v);
    uint32_t id;
    if ((v & PTAG_MASK) != PTAG_OBJECT || !(id = sr_id(cx->reuse, (uint32_t)v, 0))) {
        *valid = 0;
        return 0;
    }
    return PTAG_OBJECT | id;
}

/* Compare live deferred writes as well as arguments. A mismatch runs
 * the ordinary clone. The next invocation can build a new trace. */
static inline SrCall *sr_next(SpecCx *cx, uint64_t *key, unsigned n, int valid) {
    SrRun *r = cx->reuse;
    if (r->pos >= SR_SLOTS) return NULL;
    SrTable *t = r->table;
    SrCall *c = &t->calls[r->pos++];
    key[n++] = cx->hset | (cx->gdirty << 16);
    for (uint32_t m = cx->hset; m; m &= m-1) {
        unsigned i = __builtin_ctz(m);
        if (n + 2 > SR_WORDS) goto miss;
        key[n++] = sr_key(cx, cx->hobj[i], &valid);
        key[n++] = sr_key(cx, cx->hval[i], &valid);
    }
    for (uint32_t m = cx->gdirty; m; m &= m-1) {
        if (n >= SR_WORDS) goto miss;
        key[n++] = sr_key(cx, cx->gval[__builtin_ctz(m)], &valid);
    }
    if (!valid) goto miss;
    if (r->recording) {
        memcpy(c->key, key, n * sizeof(*key));
        return c;
    }
    if (r->pos > t->count || memcmp(c->key, key, n * sizeof(*key))) goto miss;
    if (c->cost > UINT32_MAX - cx->fuel) goto miss;
    while (cx->fuel + c->cost >= cx->fuel_cap) if (!spec_fuel_more(cx)) goto miss;
    cx->fuel += c->cost;
    return c;
miss:
    cx->reuse = NULL;
    sr_forget(t);
    return NULL;
}

static void sr_commit(SpecCx *cx) {
    SrRun *r = cx->reuse;
    if (!r) return;
    if (r->recording) r->table->count = r->pos;
    else if (r->pos) r->table->failures = 0;
}

static inline int sr_site(SpecCx *cx, uint64_t obj, uint32_t k, Pic4 *pic, uint64_t *v) {
    int ok = spec_get_site(cx, obj, k, pic, v);
    if (cx->reuse && cx->reuse->recording && ok) sr_read(cx, SR_GET, obj, k, 1, *v);
    return ok;
}
static inline int sr_element(SpecCx *cx, uint64_t obj, double index, uint64_t *v) {
    int ok = spec_get_idx(cx, obj, index, v);
    if (cx->reuse && cx->reuse->recording && ok) {
        if ((obj & PTAG_MASK) == PTAG_OBJECT && cx->cage[(uint32_t)obj] == CELL_ARRAY &&
            index >= 0 && index < 4294967295. && (double)(uint32_t)index == index)
            sr_read(cx, SR_INDEX, obj, (uint32_t)index, 1, *v);
        else cx->reuse = NULL;
    }
    return ok;
}
static inline int sr_size(SpecCx *cx, uint64_t obj, double *length) {
    int ok = spec_length(cx, obj, length);
    if (cx->reuse && cx->reuse->recording && ok) {
        if ((obj & PTAG_MASK) != PTAG_OBJECT || cx->cage[(uint32_t)obj] != CELL_ARRAY)
            cx->reuse = NULL;
        else sr_read(cx, SR_LENGTH, obj, 0, 1, f64_to_u64(*length));
    }
    return ok;
}
static inline int sr_path(SpecCx *cx, uint64_t obj, uint32_t k, Pic4 *pic, int implicit, uint64_t *v) {
    int ok = spec_get_path(cx, obj, k, pic, implicit, v);
    if (cx->reuse && cx->reuse->recording)
        sr_read(cx, implicit ? SR_IMPLICIT : SR_PATH, obj, k, ok, ok ? *v : 0);
    return ok;
}
static inline int sr_own(SpecCx *cx, uint64_t obj, uint32_t k, Pic4 *pic, uint32_t own, uint64_t *v) {
    int ok = spec_probe(cx, obj, k, pic, own, v);
    if (cx->reuse && cx->reuse->recording) sr_read(cx, SR_OWN, obj, k, ok, ok ? *v : 0);
    return ok;
}
static inline uint32_t sr_properties(SpecCx *cx, uint64_t obj) {
    uint32_t n = ibex_spec_own_count(cx->vm, obj);
    if (cx->reuse && cx->reuse->recording) sr_read(cx, SR_COUNT, obj, 0, 1, n);
    return n;
}
