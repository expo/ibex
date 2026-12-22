/* @ref LLP 0037.000#112 — check live closures, bindings, prototypes and predicate identities. */
#ifndef IBEX_READONLY_TRACE
#define IBEX_READONLY_TRACE
#define TR(x) do {if(__builtin_expect(!(x),0))return 0;}while(0)
static inline int tr_cl(const VmState *vm,uint64_t v,uint32_t id,IbexAotFn expected){
 TR((v&PTAG_MASK)==PTAG_OBJECT);
 const uint8_t *cl=vm->cage_base+(uint32_t)v;
 return *cl==CELL_CLOSURE && rd_u32(cl+OFF_CL_MOD_ID)==vm->cur_module_id &&
    rd_u32(cl+OFF_HDR_EXTRA)==id && vm->funcs[id].aot_fn==expected && vm->funcs[id].code;
}
static inline int tr_first(const uint8_t*cage,uint64_t list,uint64_t*out){
 TR((list&PTAG_MASK)==PTAG_OBJECT);
 const uint8_t *o=cage+(uint32_t)list;
 uint32_t h=rd_u32(o);
 TR((h&(255u|FLAG_ARRAY_HAS_INDEX_PROPS))==CELL_ARRAY && h>>16==1 && rd_u32(o+OFF_HDR_EXTRA));
 uint32_t st=rd_u32(o+OFF_ARR_STORAGE);
 TR(st&&cage[st]==CELL_SV_ARRAY&&rd_u32(cage+st+OFF_SVA_LEN)&&rd_u32(cage+st+OFF_HDR_EXTRA));
 uint32_t sv=rd_u32(cage+st+OFF_SVA_SLOTS);
 TR(sv!=SV_EMPTY);
 *out=unpack_sv(cage,sv);return 1;
}
static inline uint64_t tr_up(const uint8_t*cage,uint64_t fn,unsigned i){
 return unpack_sv(cage,rd_u32(cage+(uint32_t)fn+OFF_CL_UPVALS+4u*i));
}
static inline int tr_cell(const uint8_t*cage,uint64_t v,uint64_t*out){
 TR((v&PTAG_MASK)==PTAG_CELL && cage[(uint32_t)v]==CELL_UPVAL_CELL);
 *out=unpack_sv(cage,rd_u32(cage+(uint32_t)v+OFF_UPVAL_VALUE));return 1;
}
static inline int tr_predicate(VmState*vm,uint64_t fn,uint64_t recv,uint64_t arg,uint64_t*out){
 TR((fn&PTAG_MASK)==PTAG_OBJECT);
 uint8_t*cage=vm->cage_base;
 const uint8_t *n=cage+(uint32_t)fn;
 TR((rd_u32(n)&(255u|FLAG_NF_BOUND_PTR))==CELL_NATIVE_FN&&!rd_u32(n+OFF_NF_BOUND_CAP));
 uint32_t id=rd_u32(n+OFF_HDR_EXTRA);
 if(id==BID_ARRAY_IS_ARRAY)return inline_try_array_is_array(vm,cage,arg,out);
 TR(id==BID_SET_HAS&&(arg&PTAG_MASK)==PTAG_STRING);
 return ibex_try_coll_lookup_fast(vm,cage,recv,&arg,(id<<16)|1u,out);
}
#ifdef IBEX_RELATIVE_PROOF
extern int ibex_aot_relative_hit(VmState*,CallFrame*,uint64_t,uint64_t*);
#endif
static inline int tr_relative(VmState*vm,CallFrame*fp,uint64_t recv,uint32_t*left,uint64_t*out){
#ifdef IBEX_RELATIVE_PROOF
 TR(*left>4 && (*out&PTAG_MASK)==PTAG_OBJECT);
 const uint8_t *cl=vm->cage_base+(uint32_t)*out;
 TR(*cl==CELL_CLOSURE && rd_u32(cl+OFF_CL_MOD_ID)==vm->cur_module_id);
 uint32_t id=rd_u32(cl+OFF_HDR_EXTRA);
 TR(id<vm->num_funcs && vm->funcs[id].code && vm->funcs[id].aot_fn &&
    vm->funcs[id].init_kind==IBEX_RELATIVE_GETTER);
 uint64_t child=*out;
 if(!ibex_aot_relative_hit(vm,fp,recv,out)){
    TR(ibex_aot_try_checked_method(vm,fp,child,recv,ETAG_UNDEFINED,id,*left,out)==4);
 }
 *left-=4;return 1;
#else
 return 0;
#endif
}
#endif
