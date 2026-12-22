/* @ref LLP 0037.000#116 — validate a complete subtree before publishing any guest cost. */
#ifndef IBEX_TRACE_TREE
#define IBEX_TRACE_TREE
static inline int tr_walk_cl(const VmState *vm,uint64_t fn,uint32_t id,IbexAotFn entry){
    return id<vm->num_funcs && tr_cl(vm,fn,id,entry) &&
        (rd_u32(vm->cage_base+(uint32_t)fn)>>16)>=vm->funcs[id].num_upvalues;
}
static inline int tr_kind(uint8_t *cage, uint64_t v, uint8_t type) {
    return (v & PTAG_MASK) == PTAG_OBJECT && cage[(uint32_t)v] == type;
}
static inline int tr_builtin(uint8_t *cage, uint64_t v, uint32_t id) {
    TR(tr_kind(cage, v, CELL_NATIVE_FN));
    const uint8_t *n = cage + (uint32_t)v;
    return !(rd_u32(n)&FLAG_NF_BOUND_PTR) && !rd_u32(n+OFF_NF_BOUND_CAP) &&
        rd_u32(n+OFF_HDR_EXTRA)==id;
}
static inline int tr_list(VmState *vm,uint64_t list,uint32_t *size,const uint8_t **slots,uint32_t *capacity) {
    uint8_t *cage=vm->cage_base;
    TR(tr_kind(cage,list,CELL_ARRAY));
    const uint8_t *a=cage+(uint32_t)list;
    uint32_t h=rd_u32(a);
    TR(!(h&FLAG_ARRAY_HAS_INDEX_PROPS) && (h>>16==1 || (!capacity && !rd_u32(a+OFF_HDR_EXTRA))) && !rd_u32(a+OFF_ARR_PROPS) &&
        rd_u32(a+OFF_ARR_PROTO)==vm->array_proto);
    uint32_t n=rd_u32(a+OFF_HDR_EXTRA),s=rd_u32(a+OFF_ARR_STORAGE);
    *size=n;
    if(!n && !capacity)return 1;
    TR(s&&cage[s]==CELL_SV_ARRAY&&n<=rd_u32(cage+s+OFF_SVA_LEN)&&n<=rd_u32(cage+s+OFF_HDR_EXTRA));
    *slots=cage+s+OFF_SVA_SLOTS;
    if(capacity)*capacity=rd_u32(cage+s+OFF_HDR_EXTRA);
    return 1;
}
// Exclude any key that could alias an indexed property or the length of
// the temporarily extended stack, even through a prototype. Reject a key
// we cannot inspect. No string literal needs to have been materialized.
static inline int tr_named(const VmState *vm, const uint8_t *cage, uint64_t key) {
    TR((key & PTAG_MASK) == PTAG_STRING);
    const uint8_t *s=cage+(uint32_t)key,*bytes;
    uint32_t meta=rd_u32(s),units,len;
    TR(!(meta&FLAG_TWO_BYTE) && str_raw_view(vm,cage,s,meta,&bytes,&units,&len));
    TR(units==len && len && (bytes[0]<'0' || bytes[0]>'9'));
    return len!=6u || memcmp(bytes,"length",6u)!=0;
}
#endif
static __attribute__((noinline)) int no_effect_$id(VmState *vm,CallFrame *fp) {
#ifdef IBEX_RELATIVE_PROOF
    uint8_t *cage=vm->cage_base;
    uint32_t fuel=vm->fuel_budget_left;
    uint64_t root=fp->closure;
    TR(tr_walk_cl(vm,root,$fnROOT));
    TR(fuel>64 && !vm->gc_stress && vm->proto_epoch && vm->array_push_clean_epoch==vm->proto_epoch &&
        vm->fast_array_valid_epoch==vm->proto_epoch);
    // At most 16 adapter/visitor pairs plus one predicate, five nested
    // predicates and three getter frames. The trap path is shallower.
    // This C routine is iterative. Only the guest frame limits can bind.
    TR(vm->frames_end-fp>42 && vm->aot_depth+42<=IBEX_AOT_MAX_DEPTH &&
        vm->reg_stack_end-(fp->regs+fp->num_regs)>=42*256);
    uint64_t path=tr_up(cage,root,$upPATH),self,skip,labels,mirror,table,key,walk,read;
    TR(tr_kind(cage,path,CELL_OBJECT));
    TR(tr_first(cage,tr_up(cage,root,$upSELF),&self)&&self==root);
    TR(tr_first(cage,tr_up(cage,root,$upPRED),&skip)&&tr_walk_cl(vm,skip,$fnCHECK));
    TR(tr_first(cage,tr_up(cage,root,$upACCESS),&labels)&&tr_walk_cl(vm,labels,$fnKEYS));
    TR(tr_first(cage,tr_up(cage,labels,$upARG),&mirror));
    read=tr_up(cage,labels,$upSOURCE);
    TR(tr_walk_cl(vm,read,$fnTABLE));
    TR(tr_cell(cage,tr_up(cage,read,$upDICT),&table)&&tr_kind(cage,table,CELL_OBJECT));
    TR(tr_cell(cage,tr_up(cage,read,$upLABEL),&key)&&(key&PTAG_MASK)==PTAG_STRING);
    TR(vm->mod_strings[$key]&&inline_str_strict_eq(vm,cage,key,PTAG_STRING|vm->mod_strings[$key])&&vm->mod_strings[$exclude]);
    uint64_t getter,first,stack,each,one,push,holder,builtin;
    TR(ibex_aot_compact_get_by_id(vm,cage,path,$getROOT,&getter)==2&&tr_walk_cl(vm,getter,$fnCURRENT));
    TR(ibex_aot_compact_get_by_id(vm,cage,path,$getSTACK,&stack)==1);
    uint32_t base,cap;const uint8_t *data;
    TR(tr_list(vm,stack,&base,&data,&cap)&&base&&base<1000000&&!(rd_u32(cage+(uint32_t)stack)&FLAG_FROZEN));
    TR(aot_get_callee(vm,cage,path,$getGROUP,&each)&&tr_walk_cl(vm,each,$fnMANY));
    TR(aot_get_callee(vm,cage,path,$getSINGLE,&one)&&tr_walk_cl(vm,one,$fnONE));
    TR(tr_up(cage,getter,$upNOW)==tr_up(cage,each,$upEACH) && tr_up(cage,getter,$upNOW)==tr_up(cage,one,$upCALL));
    TR(aot_get_callee(vm,cage,stack,$getPUSH,&push)&&tr_builtin(cage,push,BID_ARRAY_PUSH));
    TR(inline_pic_get_own_props(cage,vm->global_obj,$array,&holder));
    TR(holder!=stack && aot_get_callee(vm,cage,holder,$getPRED,&builtin)&&tr_builtin(cage,builtin,BID_ARRAY_IS_ARRAY));
    TR(tr_first(cage,tr_up(cage,root,$upFINAL),&walk)&&tr_kind(cage,walk,CELL_PROXY));
    const uint8_t *px=cage+(uint32_t)walk;
    TR((rd_u32(px)>>16)&&!rd_u32(px+OFF_HDR_EXTRA));
    uint64_t h=unpack_sv(cage,rd_u32(px+OFF_PX_HANDLER));
    uint64_t target=unpack_sv(cage,rd_u32(px+OFF_PX_TARGET));
    TR(tr_kind(cage,h,CELL_OBJECT)&&tr_walk_cl(vm,target,$fnTAIL));
    const uint8_t *handler=cage+(uint32_t)h;
    const ByValEntry *e=inline_by_val_get_raw_4way(vm->by_val_get,rd_u32(handler+OFF_HDR_EXTRA),0xfffffffbu);
    uint64_t trap,feature,reflect,apply;
    // proxy.rs records the raw property slot under this sentinel, using
    // the same bounds as dispatch_fast_w22.c. There is no PIC kind byte.
    TR(e&&e->slot_kind<0x10000u&&inline_read_own_slot(cage,handler,rd_u32(handler)>>16,e->slot_kind,&trap)&&tr_walk_cl(vm,trap,$fnTRAP));
    TR(tr_up(cage,trap,$upFEATURE)!=stack);
    TR(ibex_aot_compact_get_by_id(vm,cage,tr_up(cage,trap,$upFEATURE),$getCONFIG,&feature)==1&&feature==ETAG_FALSE);
    TR(inline_pic_get_own_props(cage,vm->global_obj,$global,&reflect)&&reflect!=stack);
    TR(ibex_aot_compact_get_by_id(vm,cage,reflect,$getAPPLY,&apply)==1&&tr_builtin(cage,apply,BID_REFLECT_APPLY));
    first=getter;
    TR(ibex_aot_relative_hit(vm,fp,path,&first));
    TR(tr_kind(cage,first,CELL_OBJECT));
    uint64_t v0=skip,v1=path,v2=ETAG_UNDEFINED,v3=ETAG_FALSE,v4=ETAG_TRUE;
    $stable
    // Captured lists may alias the path array. Their only read is [0],
    // which is below its nonzero base. All length-dependent observations
    // are recomputed from the virtual depth or excluded by the guards.
    uint64_t nodes[256],tags[32]={0},fields[32];
    uint8_t depths[256];
    uint32_t parents[256];
    unsigned at=1,cost=0,visits=0;
    nodes[0]=first;depths[0]=0;parents[0]=fuel-left;
    while(at){
        uint64_t node=nodes[--at];
        uint32_t level=depths[at],rank=parents[at];
        TR(level<=16 && ++visits<=1200 && cost<fuel && base+level*2u<=cap);
        if(node==ETAG_NULL || node==ETAG_UNDEFINED){cost+=4;continue;}
        TR(tr_kind(cage,node,CELL_OBJECT) && node!=(PTAG_OBJECT|vm->array_proto));
        $dynamic
        uint64_t tag,keys;
        TR(ibex_aot_compact_get_by_id(vm,cage,node,$getKIND,&tag)==1&&(tag&PTAG_MASK)==PTAG_STRING);
        uint32_t slot=((uint32_t)tag>>4)&31u;
        if(tags[slot]!=tag){
            TR(tr_named(vm,cage,tag)&&!inline_str_strict_eq(vm,cage,tag,PTAG_STRING|vm->mod_strings[$exclude]));
            TR(ibex_aot_compact_get_by_val(vm,cage,table,tag,&keys)==1);
            TR(keys!=stack);
            tags[slot]=tag;fields[slot]=keys;
        }else keys=fields[slot];
        cost+=4+1+$check_cost+rank+2+2+4;
        const uint8_t *items;
        uint32_t n;
        TR(tr_list(vm,keys,&n,&items,NULL)&&n<=32);
        for(uint32_t i=0;i<n;i++){
            uint32_t sv=rd_u32(items+4u*i);TR(sv!=SV_EMPTY);
            uint64_t key=unpack_sv(cage,sv),child;
            TR(tr_named(vm,cage,key) && ibex_aot_compact_get_by_val(vm,cage,node,key,&child)==1);
            TR(level<16u && base+(level+1u)*2u<=cap);
            cost+=1+1+3+1;
            // Array.prototype can be an ordinary object with array semantics.
            TR(child!=(PTAG_OBJECT|vm->array_proto));
            if(tr_kind(cage,child,CELL_ARRAY)){
                const uint8_t *elems;uint32_t len;
                TR(child!=stack && tr_list(vm,child,&len,&elems,NULL)&&len<=256-at);
                TR(!len || (level<=14u && base+(level+2u)*2u<=cap));
                cost+=2*len;
                for(uint32_t j=0;j<len;j++){
                    uint32_t val=rd_u32(elems+4u*j);TR(val!=SV_EMPTY);
                    nodes[at]=unpack_sv(cage,val);
                    depths[at]=level+2;parents[at++]=5;
                }
            }else{
                TR(at<256 && (!tr_kind(cage,child,CELL_PROXY)));
                cost++;
                nodes[at]=child;depths[at]=level+1;parents[at++]=4;
            }
        }
    }
    TR(cost<fuel);
    vm->fuel_budget_left=fuel-cost;
    return 1;
#else
    return 0;
#endif
}
