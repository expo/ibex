//! Speculative calls between short prototype methods with a bounded undo log.
//! @ref LLP 0004#settled-decisions-post-blind-panel — no safepoints, restore all slots on a miss.
#[path = "method_region.rs"]
pub(crate) mod region;
use crate::analyze::{DecodedOp::*, FuncAnalysis};
use crate::emit::EmitCtx;
use std::collections::BTreeMap;
use std::fmt::Write;

fn eligible(fa: &FuncAnalysis) -> bool {
    fa.meta.num_params <= 2
        && fa.meta.num_regs <= 12
        && fa.insts.len() <= 60
        && fa.handlers.is_empty()
        && fa.meta.flags
            & (ibex_bc::FUNC_FLAG_ASYNC
                | ibex_bc::FUNC_FLAG_GENERATOR
                | ibex_bc::FUNC_FLAG_CLASS_CTOR
                | ibex_bc::FUNC_FLAG_NEEDS_ARGC)
            == 0
        && fa.insts.iter().all(|i| {
            matches!(
                i.op,
                LoadThis(_)
                    | LoadNull(_)
                    | LoadZero(_)
                    | AddI8N { .. }
                    | PutByVal { .. }
                    | LoadI8 { .. }
                    | LoadI32 { .. }
                    | Mov { .. }
                    | LoadUndef(_)
                    | GetById { .. }
                    | GetGlobalById { .. }
                    | PutById { .. }
                    | GetByVal { .. }
                    | CallProp0 { .. }
                    | CallProp1 { .. }
                    | CallProp2 { .. }
                    | CallThis1 { .. }
                    | CallThis2 { .. }
                    | Jmp { .. }
                    | Jmp32 { .. }
                    | JNullish { .. }
                    | JNotNullish { .. }
                    | JTrue { .. }
                    | JFalse { .. }
                    | JLess { .. }
                    | Gt { .. }
                    | Eq { .. }
                    | Neq { .. }
                    | Add { .. }
                    | BitAnd { .. }
                    | BitOr { .. }
                    | BitXor { .. }
                    | BitAndI8N { .. }
                    | ShrI8 { .. }
                    | IncDec { .. }
                    | Ret(_)
                    | RetUndef
            )
        })
}

fn enabled(methods: &BTreeMap<u16, Vec<u32>>) -> bool {
    !methods.is_empty() && methods.values().map(Vec::len).sum::<usize>() <= 64
}

pub(crate) fn at_site(ctx: &EmitCtx<'_>, atom: u16, dst: u8, args: &[u8]) -> Option<String> {
    let methods = ctx.hints.method_targets;
    if !ctx.fa.has_loops
        || !enabled(methods)
        || !methods.get(&atom)?.iter().any(|id| {
            ctx.hints.analyses[*id as usize].as_ref().is_some_and(|fa| {
                fa.meta.num_params as usize == args.len() && eligible(fa) && !fa.is_fast_leaf
            })
        })
    {
        return None;
    }
    let arg = |i| {
        args.get(i)
            .map_or_else(|| "ETAG_UNDEFINED".into(), |r| format!("r{r}"))
    };
    let dispatch = named(methods, ctx.hints.analyses, atom, args.len() as u16);
    Some(format!(
        "    if (mc_try({dispatch},vm,fp,&budget,_cp_cv,_cp_ov,{}u,{},{},&r{dst})) {{ ",
        args.len(),
        arg(0),
        arg(1)
    ))
}

// Only emit a direct edge for a single compatible prototype target. A
// replacement closure can still use the ordinary dispatcher on mismatch.
// @ref LLP 0004#bounded-prototype-method-chains-2026-12-12 — live closure guards
fn named(
    methods: &BTreeMap<u16, Vec<u32>>,
    analyses: &[Option<FuncAnalysis>],
    atom: u16,
    argc: u16,
) -> String {
    let mut ids = methods
        .get(&atom)
        .into_iter()
        .flatten()
        .copied()
        .filter(|&id| {
            analyses[id as usize]
                .as_ref()
                .is_some_and(|fa| fa.meta.num_params == argc && eligible(fa))
        });
    if let Some(id) = ids.next()
        && ids.next().is_none()
    {
        return format!("mc_direct_{id}");
    }
    "mc_dispatch".to_string()
}

pub(crate) fn helpers(
    out: &mut String,
    methods: &BTreeMap<u16, Vec<u32>>,
    analyses: &[Option<FuncAnalysis>],
    prefix: &str,
    view: &ibex_bc::ModuleView<'_>,
) {
    if !enabled(methods)
        || !analyses.iter().flatten().any(|fa| {
            fa.has_loops
                && fa.insts.iter().any(|i| match i.op {
                    CallProp0 { atom, .. } | CallProp1 { atom, .. } | CallProp2 { atom, .. } => {
                        methods.get(&atom).is_some_and(|ids| {
                            ids.iter().any(|id| {
                                analyses[*id as usize]
                                    .as_ref()
                                    .is_some_and(|f| !f.is_fast_leaf && eligible(f))
                            })
                        })
                    }
                    _ => false,
                })
        })
    {
        return;
    }
    let mut ids: Vec<_> = methods
        .values()
        .flatten()
        .copied()
        .filter(|id| analyses[*id as usize].as_ref().is_some_and(eligible))
        .collect();
    ids.sort_unstable();
    ids.dedup();
    if ids.is_empty() {
        return;
    }
    out.push_str(r#"
/* Regions move raw slots between fields.
   @ref LLP 0031.020#revised-ownership-boundary — such a module never updates boxes in place. */
#ifndef AOT_SHARES_SLOTS
#  define AOT_SHARES_SLOTS 1
#endif
/* Writes target existing nursery data slots only. No allocations, barriers
   or callbacks occur between a write and commit or reverse-order recovery. */
typedef struct { uint8_t *addr; uint32_t old; } McWrite;
typedef struct { int32_t fuel; uint32_t count; McWrite log[24]; } McTxn;

/* @ref LLP 0004#bounded-prototype-method-chains-2026-12-12 — keep all
   registers in heap format until the outer call commits. */
IBEX_ALWAYS_INLINE int mc_smi(int64_t x, uint32_t *r) {
    if (x < -268435456 || x > 268435455) return 0;
    *r = ((uint32_t)x << 3) | STAG_SMI;
    return 1;
}
IBEX_ALWAYS_INLINE int32_t mc_int(uint32_t v) { return (int32_t)v >> 3; }
/* Booleans and nullish values decide most branches without unpacking. */
IBEX_ALWAYS_INLINE uint32_t mc_truthy(VmState *vm, const uint8_t *cage, uint32_t v) {
    if (v == SV_TRUE) return 1u;
    if (v == SV_FALSE || v == SV_NULL || v == SV_UNDEFINED) return 0u;
    if ((v & 7u) == STAG_SMI) return v != STAG_SMI;
    if ((v & 7u) == STAG_OBJECT) return 1u;
    return inline_truthy(vm, cage, unpack_sv(cage, v));
}
IBEX_ALWAYS_INLINE int mc_method(VmState *vm, uint8_t *cage, const Pic4 *pic, uint32_t obj, uint32_t *cv) {
    if ((obj & STAG_MASK) != STAG_OBJECT) return 0;
    if (aot_proto_method(vm,cage,obj,pic,cv)) return 1;
    uint64_t v;
    if (!inline_pic_get_obj(vm,cage,PTAG_OBJECT|obj,pic,&v) ||
        (v & PTAG_MASK) != PTAG_OBJECT) return 0;
    *cv = (uint32_t)v;
    return 1;
}
IBEX_ALWAYS_INLINE int mc_get(VmState *vm, uint8_t *cage, const Pic4 *pic, uint32_t v, uint32_t *ret) {
    if ((v & STAG_MASK) != STAG_OBJECT) return 0;
    uint8_t *p = cage + (uint32_t)v;
    uint64_t h; memcpy(&h,p,8);
    if ((uint8_t)h != CELL_OBJECT) return 0;
    const PicEntry *e = pic->entries;
    if (e->shape_id && e->shape_id == (uint32_t)(h>>32) && (e->kind_epoch & 255u) == PIC_OWN_INLINE && e->slot < (uint16_t)(h>>16)) {
        uint32_t sv; memcpy(&sv,p + OFF_OBJ_SLOTS + e->slot * 4u,4);
        if (sv == SV_EMPTY) return 0;
        *ret = sv;
        return 1;
    }
    return 0;
}
/* Keep references and integers packed across indexed reads, too.
   Non-integral doubles need allocation, so let normal dispatch retry. */
IBEX_ALWAYS_INLINE int mc_get_index(const uint8_t *cage, uint32_t array, uint32_t key, uint32_t *out) {
    if ((array&STAG_MASK)!=STAG_OBJECT || (key&STAG_MASK)!=STAG_SMI || mc_int(key)<0) return 0;
    const uint8_t *p=cage+array;
    uint32_t m=rd_u32(p), idx=(uint32_t)mc_int(key);
    if ((m & (255u|FLAG_ARRAY_HAS_INDEX_PROPS))!=CELL_ARRAY || idx>=rd_u32(p+4)) return 0;
    uint32_t st=rd_u32(p+12);
    if (!st || idx>=rd_u32(cage+st+8)) return 0;
    const uint8_t *data=cage+st+16;
    if ((m>>16)==0) {
        double d; memcpy(&d,data+(size_t)idx*8u,8);
        return pack_sv_noalloc(f64_to_u64(d),out);
    }
    uint32_t sv=rd_u32(data+(size_t)idx*4u);
    if (sv==SV_EMPTY) return 0;
    *out=sv;
    return 1;
}
IBEX_ALWAYS_INLINE void mc_write(McTxn *t, uint8_t *addr, uint32_t bits) {
    McWrite *w = &t->log[t->count++];
    w->addr = addr;
    memcpy(&w->old,addr,4);
    memcpy(addr,&bits,4);
}
/* @ref LLP 0004#bounded-prototype-method-chains-2026-12-12 — only overwrite an
   existing element. Neither length nor storage kind can change on this path. */
IBEX_ALWAYS_INLINE int mc_put_index(VmState *vm, uint8_t *cage, McTxn *t,
        uint32_t array, uint32_t key, uint32_t val) {
    if ((array&STAG_MASK)!=STAG_OBJECT || (key&STAG_MASK)!=STAG_SMI || (val&STAG_MASK)!=STAG_SMI || t->count>22u) return 0;
    uint8_t *p=cage+(uint32_t)array;
    uint32_t m=rd_u32(p);
    if ((m & (255u|FLAG_FROZEN|FLAG_ARRAY_HAS_INDEX_PROPS))!=CELL_ARRAY) return 0;
    uint32_t idx=(uint32_t)mc_int(key), st=rd_u32(p+12);
    if (idx>=rd_u32(p+4)) return 0;
    if (!st || st-vm->nursery_start>=vm->nursery_size || idx>=rd_u32(cage+st+8)) return 0;
    uint8_t *data=cage+st+16;
    if ((m>>16)==0) {
        uint8_t *addr=data+(size_t)idx*8u;
        double number = mc_int(val);
        uint32_t bits[2]; memcpy(bits,&number,8);
        mc_write(t,addr,bits[0]);
        mc_write(t,addr+4,bits[1]);
    } else {
        if ((m>>16)>2) return 0;
        uint8_t *addr=data+(size_t)idx*4u;
        if (rd_u32(addr)==SV_EMPTY) return 0;
        mc_write(t,addr,val);
    }
    return 1;
}
IBEX_ALWAYS_INLINE uint8_t *mc_slot(VmState *vm, uint8_t *cage, McTxn *t, const Pic4 *pic, uint32_t v) {
    if ((v & STAG_MASK) != STAG_OBJECT || (uint32_t)v - vm->nursery_start >= vm->nursery_size || t->count == 24u) return 0;
    uint8_t *p = cage + (uint32_t)v;
    uint64_t h; memcpy(&h,p,8);
    const PicEntry *e = pic->entries;
    if (((uint32_t)h & (255u|FLAG_FROZEN|FLAG_OBJ_NON_CONFIG)) != CELL_OBJECT || !e->shape_id || e->shape_id != (uint32_t)(h>>32)
        || (e->kind_epoch & 255u) != PIC_OWN_INLINE || e->slot >= (uint16_t)(h>>16)) return 0;
    return p + OFF_OBJ_SLOTS + e->slot*4u;
}
IBEX_ALWAYS_INLINE int mc_put(VmState *vm, uint8_t *cage, McTxn *t, const Pic4 *pic, uint32_t v, uint32_t val) {
    uint8_t *slot=mc_slot(vm,cage,t,pic,v);
    if (!slot) return 0;
    mc_write(t,slot,val);
    return 1;
}
static int mc_dispatch(VmState *, McTxn *, unsigned, uint32_t, uint32_t, unsigned, uint32_t, uint32_t, uint32_t *);
"#);
    for &id in &ids {
        let linkage = chain_linkage(analyses[id as usize].as_ref().unwrap());
        let argc = analyses[id as usize].as_ref().unwrap().meta.num_params;
        let _=writeln!(out,"{linkage} int mc_{id}(VmState *, McTxn *, unsigned, uint32_t, uint32_t, uint32_t, uint32_t *);
IBEX_ALWAYS_INLINE int mc_direct_{id}(VmState *vm, McTxn *t, unsigned depth, uint32_t cv, uint32_t tv, unsigned argc, uint32_t a, uint32_t b, uint32_t *ret) {{
    if ((tv & STAG_MASK) != STAG_OBJECT || (cv & STAG_MASK) != STAG_OBJECT || !depth || t->fuel <= 1) return 0;
    uint8_t *p = vm->cage_base + (uint32_t)cv;
    if (*p != CELL_CLOSURE || rd_u32(p+20) != vm->cur_module_id) return 0;
    if (rd_u32(p+4) != {id}u || argc != {argc}u)
        return mc_dispatch(vm,t,depth,cv,tv,argc,a,b,ret);
    --t->fuel;
    return vm->funcs[{id}].aot_fn == {prefix}_fn_{id} && mc_{id}(vm,t,depth-1u,tv,a,b,ret);
}}");
    }
    for &id in &ids {
        body(
            out,
            analyses[id as usize].as_ref().unwrap(),
            methods,
            analyses,
            None,
        );
    }
    region::helpers(out, methods, analyses, prefix, view);
    out.push_str(r#"
static int mc_dispatch(VmState *vm, McTxn *t, unsigned depth, uint32_t cv, uint32_t tv, unsigned argc, uint32_t a, uint32_t b, uint32_t *ret) {
    if ((tv & STAG_MASK) != STAG_OBJECT || (cv & STAG_MASK) != STAG_OBJECT || !depth || t->fuel <= 1) return 0;
    uint8_t *p = vm->cage_base + (uint32_t)cv;
    uint64_t h; memcpy(&h,p,8);
    if ((uint8_t)h != CELL_CLOSURE) return 0;
    uint32_t mod; memcpy(&mod,p+20,4);
    if (mod != vm->cur_module_id) return 0;
    --t->fuel;
    switch ((uint32_t)(h>>32)) {
"#);
    for id in ids {
        let argc = analyses[id as usize].as_ref().unwrap().meta.num_params;
        let _ = writeln!(
            out,
            "case {id}u: return argc == {argc}u && vm->funcs[{id}].aot_fn == {prefix}_fn_{id} && mc_{id}(vm,t,depth-1u,tv,a,b,ret);"
        );
    }
    out.push_str(r#"
    default: return 0;
    }
}
typedef int (*McDispatch)(VmState *, McTxn *, unsigned, uint32_t, uint32_t, unsigned, uint32_t, uint32_t, uint32_t *);
IBEX_ALWAYS_INLINE int mc_try(McDispatch dispatch, VmState *vm, CallFrame *fp, uint32_t *budget, uint64_t cv, uint64_t tv, unsigned argc, uint64_t a, uint64_t b, uint64_t *ret) {
    if (vm->gc_stress || vm->frames_end - fp < 9 || vm->reg_stack_end - (fp->regs + fp->num_regs) < 96 ||
        vm->aot_depth + 8u > IBEX_AOT_MAX_DEPTH) return 0;
    McTxn t; t.count=0; t.fuel=*budget > 65u ? 65 : (int32_t)*budget;
    int32_t before=t.fuel;
    uint32_t x,y,result;
    if ((cv&PTAG_MASK)!=PTAG_OBJECT || (tv&PTAG_MASK)!=PTAG_OBJECT ||
        !pack_sv_noalloc(a,&x) || !pack_sv_noalloc(b,&y)) return 0;
    if (dispatch(vm,&t,8u,(uint32_t)cv,(uint32_t)tv,argc,x,y,&result)) {
        *ret = unpack_sv(vm->cage_base,result);
        *budget -= before - t.fuel;
        return 1;
    }
    while (t.count) { McWrite *w=&t.log[--t.count]; memcpy(w->addr,&w->old,4); }
    return 0;
}
"#);
}

// A warmed own-data store proves the address for an earlier read of the
// same property. Cross only pure operations with no incoming edges and
// no receiver reassignment. This also keeps the undo log bound valid.
fn update_read(fa: &FuncAnalysis, end: usize, obj: u8, atom: u16) -> Option<usize> {
    for j in (0..end).rev() {
        if fa.label_pcs.contains(&fa.insts[j + 1].pc) {
            return None;
        }
        let op = fa.insts[j].op;
        if crate::analyze::op_use_def(op, fa.meta.num_regs)
            .1
            .contains(obj)
        {
            return None;
        }
        match op {
            GetById {
                obj: o, atom: k, ..
            } if o == obj && k == atom => return Some(j),
            GetGlobalById { .. }
            | Add { .. }
            | AddI8N { .. }
            | BitOr { .. }
            | BitAnd { .. }
            | BitXor { .. }
            | IncDec { .. }
            | Mov { .. }
            | LoadI8 { .. }
            | LoadI32 { .. } => {}
            _ => return None,
        }
    }
    None
}

// Inline only small call-free bodies. A larger or recursive body must
// stay shared between direct sites and the polymorphic dispatcher.
fn chain_linkage(fa: &FuncAnalysis) -> &'static str {
    if fa.insts.len() <= 16
        && fa.insts.iter().all(|i| {
            !matches!(
                i.op,
                CallThis1 { .. }
                    | CallThis2 { .. }
                    | CallProp0 { .. }
                    | CallProp1 { .. }
                    | CallProp2 { .. }
            )
        })
    {
        "IBEX_ALWAYS_INLINE"
    } else {
        "static"
    }
}

pub(super) fn loaded_callee(fa: &FuncAnalysis, pos: usize, dst: u8) -> bool {
    for inst in &fa.insts[pos + 1..] {
        let (uses, defs) = crate::analyze::op_use_def(inst.op, fa.meta.num_regs);
        if uses.contains(dst) || defs.contains(dst) {
            return matches!(inst.op,CallThis1{callee,..}|CallThis2{callee,..} if callee==dst);
        }
    }
    false
}

fn body(
    out: &mut String,
    fa: &FuncAnalysis,
    methods: &BTreeMap<u16, Vec<u32>>,
    analyses: &[Option<FuncAnalysis>],
    region: Option<&region::Region>,
) {
    let id = fa.fn_id;
    let start = region.map_or(0, |r| r.start(id));
    let root = start > 0;
    let (linkage, name, extra) = match region {
        Some(r) => (
            "IBEX_ALWAYS_INLINE",
            format!("mr_{}_{id}", r.root),
            if r.fixed_globals {
                ",const McBindings *links,const uint32_t *globals,const MrOwner *owner"
            } else {
                ",const McBindings *links,const uint8_t *const *globals,const MrOwner *owner"
            },
        ),
        None => (chain_linkage(fa), format!("mc_{id}"), ""),
    };
    let _=writeln!(out,"{linkage} int {name}(VmState *vm, McTxn *t, unsigned depth, uint32_t tv, uint32_t a, uint32_t b, uint32_t *ret{extra}) {{
        uint8_t *cage=vm->cage_base; const Pic4 *ics=vm->funcs[{id}].ics;");
    if let Some(region) = region {
        region.guard_receiver(out, id);
    } else {
        // @ref LLP 0024#11-typed-tier-2026-12-12 — a typed root runs through its own entry
        let _ = writeln!(out, "#ifdef WH_ROOT_{id}\n    return 0;\n#elif defined(TY_HOT)\n    if (TY_HOT(vm->funcs[{id}])) return 0;\n#endif");
    }
    for r in 0..fa.meta.num_regs {
        let init = match r {
            0 if fa.meta.num_params > 0 => "a",
            1 if fa.meta.num_params > 1 => "b",
            _ => "SV_UNDEFINED",
        };
        let _ = writeln!(out, "uint32_t r{r}={init};");
    }
    if let Some(r) = region
        && root
    {
        let _ = writeln!(out, "  r{}=tv;", r.receiver);
    }
    // Every successful load is a data read and every successful store
    // overwrites an own slot. Any write or call may alias any receiver.
    let mut fields = BTreeMap::<(u8, u16), u8>::new();
    // Register -> position of the header load that checked it (region code only).
    let mut headers = BTreeMap::<u8, usize>::new();
    let mut reads = BTreeMap::new();
    let mut writes = BTreeMap::new();
    for (end, i) in fa.insts.iter().enumerate() {
        if let PutById { obj, atom, ic, .. } = i.op
            && let Some(start) = update_read(fa, end, obj, atom)
        {
            reads.insert(start, ic);
            writes.insert(end, start);
        }
    }
    for (pos, i) in fa.insts.iter().enumerate().skip(start) {
        if fa.label_pcs.contains(&i.pc) {
            fields.clear();
            headers.clear();
            let _ = writeln!(out, "P{}: ;", i.pc);
        }
        let jump = |target| {
            if root && target <= i.pc {
                "{if(t->fuel<=1)return 0; --t->fuel; return 1;}".to_owned()
            } else if target <= i.pc {
                format!("{{if(t->fuel<=1)return 0; --t->fuel; goto P{target};}}")
            } else {
                format!("goto P{target};")
            }
        };
        // Region code also reuses a field read through the same register, with the same rules.
        let reuse = match i.op {
            GetById { dst, obj, atom, .. } if region.is_some_and(|r| !r.is_loaded(id, pos)) && !loaded_callee(fa, pos, dst) => {
                fields.get(&(obj, atom)).map(|src| format!("r{dst}=r{src}; /* reuse packed field */"))
            }
            _ => None,
        };
        // @ref LLP 0024#10-closed-world-region-layouts-2026-12-13 — one header load per register
        let mut header = |obj: u8| match headers.get(&obj) {
            Some(&at) => (String::new(), format!("h{at}")),
            None => {
                headers.insert(obj, pos);
                (format!("if((r{obj}&STAG_MASK)!=STAG_OBJECT)return 0;uint64_t h{pos}=mr_hdr(cage,r{obj});"), format!("h{pos}"))
            }
        };
        let line = if let Some(line) = reuse {
            line
        } else if let Some(call) = region.and_then(|r| r.instruction(fa, pos)) {
            call
        } else {
            match i.op {
            RetUndef if root=>"return 2;".into(),
            LoadThis(d)=>format!("r{d}=tv;"),
            Mov{dst,src}=>format!("r{dst}=r{src};"),
            LoadNull(d)=>format!("r{d}=SV_NULL;"),
            LoadUndef(d)=>format!("r{d}=SV_UNDEFINED;"),
            AddI8N{dst,src,imm}=>format!("if((r{src}&7u)!=STAG_SMI||!mc_smi((int64_t)mc_int(r{src})+({imm}),&r{dst}))return 0;"),
            PutByVal{obj,key,val}=>format!("if(!mc_put_index(vm,cage,t,r{obj},r{key},r{val}))return 0;"),
            LoadZero(d)=>format!("r{d}=STAG_SMI;"),
            LoadI8{dst,imm}=>format!("if(!mc_smi({imm},&r{dst}))return 0;"),
            LoadI32{dst,imm}=>format!("if(!mc_smi({imm},&r{dst}))return 0;"),
            Ret(r)=>format!("*ret=r{r};return 1;"),
            RetUndef=>"*ret=SV_UNDEFINED;return 1;".into(),
            GetById{dst,obj,..} if reads.contains_key(&pos)=>format!("uint8_t *slot{pos}=mc_slot(vm,cage,t,&ics[{}],r{obj}); if(!slot{pos}||(r{dst}=rd_u32(slot{pos}))==SV_EMPTY)return 0;",reads[&pos]),
            PutById{val,..} if writes.contains_key(&pos)=>format!("mc_write(t,slot{},r{val});",writes[&pos]),
            GetById{dst,obj,ic,atom}=>match fields.get(&(obj,atom)) {
                Some(src)=>format!("r{dst}=r{src}; /* reuse packed field */"),
                // Keep the large prototype lookup out of ordinary field reads.
                // A wrong hint just aborts the transaction and replays normally.
                None if loaded_callee(fa,pos,dst)=>format!("if(!mc_method(vm,cage,&ics[{ic}],r{obj},&r{dst}))return 0;"),
                None=>match region.and_then(|r| r.site(id,ic)) {
                    Some((q,slot))=>{let (load,h)=header(obj);format!("{load}if(!mr_get_c(cage,{h},owner->ps[{q}],{slot}u,r{obj},&r{dst}))return 0;")},
                    None=>format!("if(!mc_get(vm,cage,&ics[{ic}],r{obj},&r{dst}))return 0;"),
                },
            },
            PutById{obj,val,ic,..}=>match region.and_then(|r| r.site(id,ic)) {
                Some((q,slot))=>{let (load,h)=header(obj);format!("{load}if(!mr_put_c(vm,cage,t,{h},owner->ps[{q}],{slot}u,r{obj},r{val}))return 0;")},
                None=>format!("if(!mc_put(vm,cage,t,&ics[{ic}],r{obj},r{val}))return 0;"),
            },
            GetByVal{dst,obj,key}=>format!("if(!mc_get_index(cage,r{obj},r{key},&r{dst}))return 0;"),
            GetGlobalById{dst,ic,..}=>format!("{{const uint8_t *p=cage+vm->global_obj;uint64_t h;memcpy(&h,p,8);const PicEntry *e=ics[{ic}].entries;
             uint32_t cap=(uint16_t)(h>>16),slot=e->slot; if(!e->shape_id || e->shape_id!=(uint32_t)(h>>32))return 0;
             if((e->kind_epoch&255u)==PIC_OWN_OVERFLOW)slot+=cap;else if((e->kind_epoch&255u)!=PIC_OWN_INLINE||slot>=cap)return 0;
             if(!inline_read_own_sv(cage,p,cap,slot,&r{dst}))return 0;}}"),
            CallProp0{obj,dst,ic,atom,..}|CallProp1{obj,dst,ic,atom,..}|CallProp2{obj,dst,ic,atom,..}=>{
                let argc=match i.op {CallProp1{..}=>1,CallProp2{..}=>2,_=>0};
                let dispatch=named(methods,analyses,atom,argc);
                let args=match i.op{CallProp1{a0,..}=>format!("1,r{a0},0"),CallProp2{a0,a1,..}=>format!("2,r{a0},r{a1}"),_=>"0,0,0".into()};
                format!("{{uint32_t cv;if(!mc_method(vm,cage,&ics[{ic}],r{obj},&cv)||!{dispatch}(vm,t,depth,cv,r{obj},{args},&r{dst}))return 0;}}")
            }
            CallThis1{dst,callee,this_r,a0}=>format!("if(!mc_dispatch(vm,t,depth,r{callee},r{this_r},1,r{a0},0,&r{dst}))return 0;"),
            CallThis2{dst,callee,this_r,a0,a1}=>format!("if(!mc_dispatch(vm,t,depth,r{callee},r{this_r},2,r{a0},r{a1},&r{dst}))return 0;"),
            Jmp{target}|Jmp32{target}=>jump(target),
            JNullish{cond,target}=>format!("if(r{cond}==SV_NULL||r{cond}==SV_UNDEFINED){}",jump(target)),
            JNotNullish{cond,target}=>format!("if(r{cond}!=SV_NULL&&r{cond}!=SV_UNDEFINED){}",jump(target)),
            JTrue{cond,target}|JFalse{cond,target}=>format!("if({}mc_truthy(vm,cage,r{cond})){}",if matches!(i.op,JFalse{..}){"!"}else{""},jump(target)),
            JLess{a,b,target}=>format!("if((r{a}&7u)!=STAG_SMI||(r{b}&7u)!=STAG_SMI)return 0;if(mc_int(r{a})<mc_int(r{b})){}",jump(target)),
            Eq{dst,a,b}|Neq{dst,a,b}|Gt{dst,a,b}|Add{dst,a,b}|BitAnd{dst,a,b}|BitOr{dst,a,b}|BitXor{dst,a,b}=>{
                let e=match i.op {
                    Eq{..}=>"x==y?SV_TRUE:SV_FALSE",
                    Neq{..}=>"x!=y?SV_TRUE:SV_FALSE",
                    Gt{..}=>"(int32_t)x>(int32_t)y?SV_TRUE:SV_FALSE",
                    Add{..}=>"x+y-STAG_SMI",
                    BitAnd{..}=>"x&y",BitOr{..}=>"x|y",_=>"(x^y)|STAG_SMI"
                };
                let guard=if matches!(i.op,Add{..}) {
                    "if ((uint32_t)(mc_int(x)+mc_int(y))+268435456u>536870911u)return 0;"
                } else {""};
                format!("{{uint32_t x=r{a},y=r{b};if((x&7u)!=STAG_SMI||(y&7u)!=STAG_SMI)return 0;{guard}r{dst}={e};}}")
            }
            IncDec{dst,old,delta}=>format!("if((r{old}&7u)!=STAG_SMI||!mc_smi(mc_int(r{old})+({delta}),&r{dst}))return 0;"),
            BitAndI8N{dst,src,imm}=>format!("if((r{src}&7u)!=STAG_SMI||!mc_smi(mc_int(r{src})&({imm}),&r{dst}))return 0;"),
            ShrI8{dst,src,imm}=>format!("if((r{src}&7u)!=STAG_SMI||!mc_smi(mc_int(r{src})>>{},&r{dst}))return 0;",imm&31),
            _=>unreachable!(),
        }
        };
        let (_, defs) = crate::analyze::op_use_def(i.op, fa.meta.num_regs);
        fields.retain(|&(obj, _), val| !defs.contains(obj) && !defs.contains(*val));
        headers.retain(|&r, _| !defs.contains(r));
        match i.op {
            GetById { dst, obj, atom, .. } if dst != obj => {
                fields.insert((obj, atom), dst);
            }
            PutById { obj, val, atom, .. } => {
                fields.clear();
                fields.insert((obj, atom), val);
            }
            PutByVal { .. }
            | CallThis1 { .. }
            | CallThis2 { .. }
            | CallProp0 { .. }
            | CallProp1 { .. }
            | CallProp2 { .. } => fields.clear(),
            _ => {}
        }
        let _ = writeln!(out, "  {line}");
    }
    out.push_str("return 0;\n}\n");
}
