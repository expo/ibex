/* @ref LLP 0004#transactional-word-operations-and-string-scans-2026-12-12
 * Only in standalone whole-program code. The directory is a hint. Recheck
 * all operands, even if the same sequence of requests appears to repeat.
 * The log holds integers only, never VM references or generated code. */
#if defined(__aarch64__) && defined(__ARM_NEON)
#include <arm_neon.h>
#define IBEX_WORD_NEON 1
#endif
#define IBEX_WORD_HISTORY 1
enum { WP_BUCKETS = 16384, WP_WORDS = 320 * 1024, WP_LIMIT = 128 };
typedef struct {
    uint32_t data[WP_WORDS], head[WP_BUCKETS], used, next, misses, skip;
    uint32_t seen[WP_BUCKETS];
} WordHistory;
static _Thread_local WordHistory wp_history;

typedef struct {
    uint32_t data[WP_LIMIT], size, bucket;
} WordMiss;

static int wp_match(const uint32_t *p, const uint32_t *key, unsigned keys,
                    const uint32_t *src, unsigned n, const uint32_t *dst, unsigned m) {
    return !memcmp(p, key, keys*4) && !memcmp(p+keys, src, n*4) && !memcmp(p+keys+n, dst, m*4);
}

static __attribute__((noinline)) int wp_lookup(WordMiss *miss, const uint32_t *key, unsigned keys,
        const uint32_t *src, unsigned n, uint32_t *dst, unsigned m, uint32_t *fuel, int64_t *index) {
    unsigned size=keys+n+m, total=size+m+3;
    if (!n || !m || total>WP_LIMIT) return 0;
    WordHistory *h=&wp_history;
    /* Changing inputs should not keep paying the comparison and copy
     * cost. Allow two passes through a working set before backing off. */
    if (h->skip) { --h->skip; return 0; }
    if (++h->misses > WP_BUCKETS/2) {
        h->skip=4*WP_BUCKETS;
        h->misses=0;
        return 0;
    }
    uint32_t hash=src[0]*2654435761u ^ dst[0]*22695477u ^ src[n-1]*668265263u ^ dst[m/2]*374761393u;
    unsigned b=hash>>(32-14);
    uint32_t off=h->next;
    if (off+total>h->used || !wp_match(h->data+off,key,keys,src,n,dst,m)) {
        off=h->head[b];
        if (off+total>h->used || !wp_match(h->data+off,key,keys,src,n,dst,m)) {
            /* Wait for a recurring fingerprint before copying any inputs. */
            uint16_t tag=(uint16_t)hash | 1u;
            uint32_t pair=h->seen[b];
            h->seen[b]=(pair<<16)|tag;
            if ((uint16_t)pair!=tag && (pair>>16)!=tag) return 0;
            miss->bucket=b;
            miss->size=size;
            memcpy(miss->data,key,keys*4);
            memcpy(miss->data+keys,src,n*4);
            memcpy(miss->data+keys+n,dst,m*4);
            return 0;
        }
    }
    const uint32_t *p=h->data+off+size;
    if (p[0]>=*fuel) return 0;
    *fuel-=p[0];
    memcpy(index,p+1,8);
    memcpy(dst,p+3,m*4);
    h->misses=0;
    h->next=off+total;
    return 1;
}

static __attribute__((noinline)) void wp_save(const WordMiss *miss, const uint32_t *dst,
                                              unsigned m, uint32_t cost, int64_t index) {
    WordHistory *h=&wp_history;
    unsigned total=miss->size+3+m;
    if (total>WP_WORDS-h->used) {
        memset(h->head,0,sizeof h->head);
        h->used=h->next=0;
    }
    h->head[miss->bucket]=h->used;
    uint32_t *p=h->data+h->used;
    memcpy(p,miss->data,miss->size*4);
    p+=miss->size;
    p[0]=cost;
    memcpy(p+1,&index,8);
    memcpy(p+3,dst,m*4);
    h->used+=total;
}
