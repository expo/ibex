#ifndef IBEX_AOT_PATH_STORES
#define IBEX_AOT_PATH_STORES
/* @ref LLP 0037.000.000#3 — use the ordinary live cache, preserving
 * its capacity, addition and barrier rules. A distinct but equal
 * string still needs the VM's content comparison. */
IBEX_ALWAYS_INLINE int ib4_named_put(VmState *vm,uint8_t *c,uint64_t v,
                                      uint64_t key,uint64_t value,int verify) {
    if((v&PTAG_MASK)!=PTAG_OBJECT || (key&PTAG_MASK)!=PTAG_STRING) return 0;
    uint32_t obj=(uint32_t)v,k=(uint32_t)key;
    uint8_t *o=c+obj;
    uint32_t header=rd_u32(o);
    if ((header&(255u|FLAG_FROZEN))!=CELL_OBJECT) return 0;
    uint32_t shape=rd_u32(o+OFF_HDR_EXTRA);
    uint32_t hash=rd_u32(c+k+8);
    if (!hash || (rd_u32(c+k)&FLAG_TWO_BYTE)) goto generic;
    uint32_t bucket=((shape*2654435761u)^(hash*40503u))&4094u;
    const ByValEntry *entry=vm->by_val_put+bucket;
    if (entry->shape_id==shape) {
        if (entry->key_str!=k) goto generic;
    } else {
        ++entry;
        if (entry->shape_id!=shape || entry->key_str!=k) goto generic;
    }
    if (verify && entry!=inline_by_val_lookup_2way(vm,c,vm->by_val_put,shape,k))
        __builtin_trap();
    return inline_by_val_put_apply(vm,c,obj,o,header,entry,value);
generic:
    return ibex_aot_compact_put_by_val(vm,c,v,key,value);
}

/* Never bypass the indexed prototype check for holes. The shared
 * helper performs any required sampling, fill and write barrier. */
IBEX_ALWAYS_INLINE int ib4_array_put(VmState *vm,uint8_t *c,uint64_t v,
                                     int32_t index,uint64_t value) {
    if((v&PTAG_MASK)!=PTAG_OBJECT || index<0) return 0;
    uint8_t *o=c+(uint32_t)v;
    uint32_t m=rd_u32(o), i=(uint32_t)index;
    if ((m&(255u|FLAG_FROZEN|FLAG_ARRAY_HAS_INDEX_PROPS))!=CELL_ARRAY) return 0;
    if ((m>>16)==2u && i<rd_u32(o+OFF_HDR_EXTRA)) {
        uint32_t storage=rd_u32(o+OFF_ARR_STORAGE);
        if(storage) return inline_arr_sv_put_fast(vm,c,o,2u,storage,i,value);
    }
    return ibex_aot_compact_put_by_val(vm,c,v,ib4_box_i(index),value);
}
#endif
