/* @ref LLP 0033#8-local-closures — private objects and checked calls.
 * No operation here calls JS, allocates in the VM heap or writes a VM value. */
enum { LC_CELL, LC_FN, LC_ARRAY, LC_RECORD, LC_ARGUMENTS, LC_LIMIT = 65536 };
typedef struct {
    uint32_t kind, len, cap, id;
    uint64_t *data;
} LcObject;
#include <stdlib.h>
typedef struct {
    uint64_t words[131072];
    LcObject objects[LC_LIMIT];
} LcArena;
#define LC_ARGS SpecCx *cx, LcObject *cl, uint64_t self, unsigned n, const uint64_t *args, uint64_t *res
static int lc_dispatch(unsigned id, LC_ARGS);
#define LC(x) do { if (__builtin_expect(!(x),0)) SPEC_BAIL; } while (0)
#define LC_D(i) u64_to_f64(r[i])
#define LC_NUM(i) LC(r[i] < FIRST_TAG_BITS)
#define LC_TICK() LC(++cx->fuel <= (1u<<20) && (cx->fuel < cx->fuel_cap || spec_fuel_more(cx)))

static inline LcObject *lc_obj(SpecCx *cx, uint64_t v) {
    return SPEC_IS_ARENA(v) ? &((LcArena *)cx->arena)->objects[(uint32_t)v] : NULL;
}
static inline uint64_t *lc_alloc(SpecCx *cx, unsigned words) {
    if (words > (cx->cap-cx->top)/8) return NULL;
    uint64_t *p = (uint64_t *)(cx->arena+cx->top);
    cx->top += words*8;
    return p;
}
static int lc_new(SpecCx *cx, unsigned kind, unsigned n, unsigned id, uint64_t init, uint64_t *out) {
    if (++cx->pad >= LC_LIMIT) return 0;
    uint64_t *data = lc_alloc(cx,n);
    if (!data) return 0;
    for (unsigned i=0;i<n;++i) data[i]=init;
    ((LcArena *)cx->arena)->objects[cx->pad]=(LcObject){kind,n,n,id,data};
    *out=SPEC_ATAG | cx->pad;
    return 1;
}
static int lc_slot(SpecCx *cx, uint64_t v, unsigned kind, unsigned idx, uint64_t *value, int store) {
    LcObject *o=lc_obj(cx,v);
    if (!o || o->kind!=kind || idx>=o->len) return 0;
    if (store) o->data[idx]=*value;
    else *value=o->data[idx];
    return 1;
}
static int lc_array(SpecCx *cx, unsigned cap, unsigned n, const uint64_t *args, uint64_t *out) {
    if (n>cap || !lc_new(cx,LC_ARRAY,cap,0,ETAG_EMPTY,out)) return 0;
    LcObject *o=lc_obj(cx,*out);
    o->len=n;
    if (args && n) memcpy(o->data,args,8*n);
    return 1;
}
static int lc_arguments(SpecCx *cx, uint64_t v, uint64_t *out) {
    LcObject *o=lc_obj(cx,v);
    if (!o || o->kind!=LC_ARRAY || !lc_array(cx,o->len,o->len,o->data,out)) return 0;
    lc_obj(cx,*out)->kind=LC_ARGUMENTS;
    return 1;
}
static int lc_length(SpecCx *cx, uint64_t v, uint64_t *out) {
    LcObject *o=lc_obj(cx,v);
    if (!o || (o->kind!=LC_ARRAY && o->kind!=LC_ARGUMENTS)) return 0;
    *out=f64_to_u64(o->len);
    return 1;
}
static int lc_at(SpecCx *cx, uint64_t v, uint64_t key, uint64_t *val, int store) {
    LcObject *o=lc_obj(cx,v);
    double k=u64_to_f64(key);
    if (!o || (o->kind!=LC_ARRAY && o->kind!=LC_ARGUMENTS) || !(k>=0 && k<SPEC_ARENA_WORDS) || k!=(uint32_t)k) return 0;
    unsigned i=(uint32_t)k;
    if (!store) {
        if (i>=o->len || o->data[i]==ETAG_EMPTY) return 0;
        *val=o->data[i]; return 1;
    }
    if (o->kind!=LC_ARRAY) return 0;
    if (i>=o->cap) {
        unsigned cap=i*2+4;
        uint64_t *p=lc_alloc(cx,cap);
        if (!p) return 0;
        memcpy(p,o->data,o->len*8);
        o->data=p; o->cap=cap;
    }
    while (o->len<=i) o->data[o->len++]=ETAG_EMPTY;
    o->data[i]=*val;
    return 1;
}
static int lc_push(SpecCx *cx, uint64_t v, uint64_t val, uint64_t *out) {
    LcObject *o=lc_obj(cx,v);
    if (!o || !lc_at(cx,v,f64_to_u64(o->len),&val,1)) return 0;
    *out=f64_to_u64(o->len); return 1;
}
/* Only ordinary objects supply fields. A constructor must already have an
 * own prototype. Never synthesize a lazily materialized property. */
static int lc_read(SpecCx *cx, uint64_t obj, unsigned key, int status, uint64_t *out) {
    if ((obj&PTAG_MASK)!=PTAG_OBJECT) return 0;
    unsigned kind=cx->cage[(uint32_t)obj];
    int ctor=kind==CELL_CLOSURE && key==LC_PROTO;
    if (kind!=CELL_OBJECT && !ctor) return 0;
    Pic4 scratch[2]={0};
    uint64_t value=ETAG_UNDEFINED;
    if (key==UINT32_MAX || spec_get_path(cx,obj,key,scratch,ctor,&value)!=status) return 0;
    sr_read(cx,ctor?SR_IMPLICIT:SR_PATH,obj,key,status,value);
    *out=value;
    return cx->reuse!=NULL;
}
static int lc_field(SpecCx *cx, uint64_t v, unsigned key, uint64_t *val, int store) {
    LcObject *o=lc_obj(cx,v);
    if (!o) return !store && lc_read(cx,v,key,1,val);
    if (o->kind==LC_ARRAY) return key==LC_PUSH && !store && lc_read(cx,PTAG_OBJECT|cx->vm->array_proto,key,1,val);
    if (o->kind!=LC_RECORD) return 0;
    for (unsigned i=0;i<o->len;i+=2) {
        if (o->data[i]!=key) continue;
        if (store) o->data[i+1]=*val;
        else *val=o->data[i+1];
        return 1;
    }
    uint64_t unused;
    if (!store || o->len==o->cap || !lc_read(cx,PTAG_OBJECT|o->id,key,2,&unused)) return 0;
    o->data[o->len++]=key; o->data[o->len++]=*val;
    return 1;
}
static int lc_instance(SpecCx *cx, uint64_t v, uint64_t f, uint64_t *out) {
    uint64_t proto;
    if (!sr_instance(cx,f,&proto)) return 0;
    sr_read(cx,SR_INSTANCE,f,0,1,proto);
    if (!cx->reuse) return 0;
    LcObject *o=lc_obj(cx,v);
    if (o) {
        if (o->kind==LC_RECORD && o->id==(uint32_t)proto) *out=ETAG_TRUE;
        else if (o->kind==LC_ARRAY && cx->vm->array_proto==(uint32_t)proto) *out=ETAG_TRUE;
        else return 0;
    } else if ((v&PTAG_MASK)==PTAG_OBJECT) {
        if (!spec_is_inst(cx,v,proto)) return 0;
        *out=ETAG_TRUE;
    } else *out=ETAG_FALSE;
    return 1;
}
static inline int lc_truth(SpecCx *cx, uint64_t v) {
    return SPEC_IS_ARENA(v) || inline_truthy(cx->vm,cx->cage,v);
}
static int lc_equal(SpecCx *cx, uint64_t a, uint64_t b, int loose, int *out) {
    if (a<FIRST_TAG_BITS && b<FIRST_TAG_BITS) { *out=u64_to_f64(a)==u64_to_f64(b); return 1; }
    if ((a&PTAG_MASK)==PTAG_STRING && (b&PTAG_MASK)==PTAG_STRING) {
        const uint8_t *x=cx->cage+(uint32_t)a,*y=cx->cage+(uint32_t)b,*s,*t;
        uint32_t m=rd_u32(x),n=rd_u32(y),l,r,i,j;
        if (((m^n)&FLAG_TWO_BYTE) || !str_raw_view(cx->vm,cx->cage,x,m,&s,&l,&i) ||
            !str_raw_view(cx->vm,cx->cage,y,n,&t,&r,&j)) return 0;
        *out=l==r && i==j && (!i || !memcmp(s,t,i));
        return 1;
    }
    if (loose && a!=b) return 0;
    *out=a==b; return 1;
}
static int lc_call(SpecCx *cx, uint64_t f, uint64_t self, unsigned n, const uint64_t *args, int construct, uint64_t *out) {
    LcObject *cl=lc_obj(cx,f);
    unsigned id;
    if (cl) {
        if (cl->kind!=LC_FN || construct) return 0;
        id=cl->id;
    } else {
        id=spec_fid(cx,f);
        if (id==UINT32_MAX) {
            unsigned bid=spec_bid(cx,f);
            if (bid==BID_ARRAY_PUSH && !construct && n==1) return lc_push(cx,self,args[0],out);
            if (bid!=BID_ARRAY_CTOR || f!=(PTAG_OBJECT|cx->vm->array_ctor) || !construct || n>1) return 0;
            double len=n?u64_to_f64(args[0]):0;
            return len>=0 && len<SPEC_ARENA_WORDS && len==(uint32_t)len && lc_array(cx,len,len,NULL,out);
        }
        if (construct) {
            uint64_t proto;
            if (!lc_read(cx,f,LC_PROTO,1,&proto) || (proto&PTAG_MASK)!=PTAG_OBJECT ||
                cx->cage[(uint32_t)proto]!=CELL_OBJECT || !lc_new(cx,LC_RECORD,4,(uint32_t)proto,0,&self)) return 0;
            lc_obj(cx,self)->len=0;
        }
    }
    if (!construct && self!=ETAG_UNDEFINED) return 0;
    LC_TICK();
    LC(++cx->depth<=200 && lc_dispatch(id,cx,cl,self,n,args,out));
    cx->depth--;
    if (construct) { LC(*out==ETAG_UNDEFINED); *out=self; }
    return 1;
L_bail: return 0;
}
/* A changing input should pay just a scalar comparison. This profile
 * admits a candidate only. The graph, including arguments, is still
 * validated independently before returning a previously computed value. */
typedef struct { uint64_t last[4]; unsigned seen, failures; } LcProfile;
static int lc_entry(VmState *vm, CallFrame *fp, unsigned id, uint64_t *out, LcProfile *profile) {
    if (vm->gc_stress || vm->fuel_remaining_u64!=UINT64_MAX || vm->fuel_budget_left<2 || vm->aot_depth>=IBEX_AOT_MAX_DEPTH-200 ||
        vm->frames_end-fp<202 || vm->reg_stack_end-fp->regs<202*64 ||
        vm->array_push_clean_epoch!=vm->proto_epoch) return 0;
    uint64_t roots[7]={PTAG_OBJECT|vm->global_obj, PTAG_OBJECT|vm->array_proto, PTAG_OBJECT|vm->array_ctor};
    for (unsigned i=0;i<fp->argc;i++) {
        if (fp->regs[i]>=FIRST_TAG_BITS) return 0;
        roots[i+3]=fp->regs[i];
    }
    if (!profile->seen || memcmp(profile->last,fp->regs,fp->argc*8)) {
        memcpy(profile->last,fp->regs,fp->argc*8);
        profile->seen=1;
        return 0;
    }
    SpecCx storage,*cx=&storage;
    if (!spec_cx_init(cx,vm)) return 0;

    SrRun run={0};
    sr_begin(cx,&run,id|0x80000000u,roots,3+fp->argc);
    if (!cx->reuse) return 0;
    SrCall *saved=&run.table->calls[0];
    uint64_t result;
    if (run.recording) {
        LcArena *arena=malloc(sizeof *arena);
        if (!arena) return 0;
        cx->arena=(uint8_t *)arena;
        cx->cap=sizeof arena->words;
        cx->pad=0;
        int ok=lc_dispatch(id,cx,NULL,ETAG_UNDEFINED,fp->argc,fp->regs,&result);
        free(arena);
        LC(ok);
        LC(cx->reuse && (result<FIRST_TAG_BITS || result==ETAG_TRUE || result==ETAG_FALSE));
        saved->cost=cx->fuel;
        saved->result[0]=result;
        run.pos=1;
    } else {
        result=saved->result[0]; cx->fuel=saved->cost;
    }
    LC(spec_fuel_commit(vm,cx->fuel));
#ifdef IBEX_SPEC_TRACE
    if (run.recording) fprintf(stderr,"local %u: fuel %u, edges %u\n",id,cx->fuel,run.table->edges);
#endif
    sr_commit(cx);
    *out=result;
    return 1;
L_bail:
    profile->failures++;
    return 0;
}
