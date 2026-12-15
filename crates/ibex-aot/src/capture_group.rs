//! @ref LLP 0004#closure-and-argument-groups-2026-12-12 — publish only
//! completely initialized nursery groups, with the original code on a miss.
use crate::analyze::DecodedOp::*;
use crate::emit::EmitCtx;
use std::fmt::Write;

#[path = "recursive_entry.rs"]
mod recursive_entry;

pub(crate) fn at(ctx: &EmitCtx<'_>, idx: usize) -> Option<(String, usize)> {
    let code = &ctx.fa.insts[idx..];
    let mut out = String::new();
    let span = match code[0].op {
        NewClosure {
            dst,
            fn_id,
            nuv: n @ 3..=24,
        } => {
            let stores = code.get(1..=usize::from(n))?;
            let mut values = Vec::new();
            for (i, inst) in stores.iter().enumerate() {
                let SetClosureUpval { cl, idx: slot, val } = inst.op else {
                    return None;
                };
                if cl != dst || usize::from(slot) != i || val == dst {
                    return None;
                }
                values.push(format!("r{val}"));
            }
            writeln!(
                out,
                "    do {{ /* grouped closure captures */
        uint32_t off=vm->nursery_ptr, size=(24u+{n}u*4u+7u)&~7u;
        if (vm->gc_stress || off>vm->nursery_end || size>vm->nursery_end-off) break;
        const uint64_t values[{n}]={{{}}};
        uint32_t packed[{n}], i=0;
        for (;i<{n}u;++i) {{
            uint64_t v=values[i];
            if ((v&PTAG_MASK)==PTAG_CELL) packed[i]=(uint32_t)v|STAG_CELL;
            else if (!pack_sv_noalloc(v,&packed[i])) break;
        }}
        if (i!={n}u) break;
        uint64_t header[3]={{CELL_CLOSURE|({n}u<<16)|((uint64_t){fn_id}u<<32),
            vm->function_proto,(uint64_t)vm->cur_module_id<<32}};
        memcpy(cage+off,header,24);
        memcpy(cage+off+24,packed,sizeof(packed));
        vm->nursery_ptr=off+size;
        r{dst}=PTAG_OBJECT|off;",
                values.join(",")
            )
            .ok()?;
            usize::from(n)
        }
        Construct { dst, base, argc: 2 } if ctx.hints.has_pair && !ctx.frame_backed => {
            let Construct {
                dst: outer,
                base: next,
                argc: 2,
            } = code.get(1)?.op
            else {
                return None;
            };
            // The result of the inner constructor is the tail of the outer
            // object. The first call validates both transitions and produces
            // a fully initialized template, including any unused capacity.
            if usize::from(next) + 3 != usize::from(dst) {
                return None;
            }
            let [head, tail, other] = [
                usize::from(base) + 2,
                usize::from(base) + 3,
                usize::from(next) + 2,
            ];
            let prefix = ctx.prefix;
            writeln!(
                out,
                "    do {{ /* nested pair allocation */
        uint64_t inner;
        uint32_t v;
        if (budget<=2u || vm->aot_depth>=IBEX_AOT_MAX_DEPTH || fp+1>=vm->frames_end ||
            vm->reg_stack_end-(fp->regs+fp->num_regs)<24 || r{base}!=r{next} ||
            !pack_sv_noalloc(r{other},&v)) break;
        uint32_t saved=vm->nursery_ptr;
        if (!{prefix}_pair(vm,cage,r{base},r{head},r{tail},&inner)) break;
        uint32_t off=vm->nursery_ptr;
        const uint8_t *o=cage+(uint32_t)inner;
        uint32_t bytes=OFF_OBJ_SLOTS + (rd_u32(o)>>16)*4u;
        if (bytes>vm->nursery_end-off) {{ vm->nursery_ptr=saved; break; }}
        memcpy(cage+off,o,bytes);
        uint32_t fields[2]={{v,(uint32_t)inner}};
        memcpy(cage+off+OFF_OBJ_SLOTS,fields,8);
        vm->nursery_ptr+=bytes;
        budget-=2u; r{dst}=inner; r{outer}=PTAG_OBJECT|off;"
            )
            .ok()?;
            for i in [idx, idx + 1] {
                crate::dataview_opt::emit_dv_invalidate(&mut out, &ctx.dv_plan, i);
                crate::ta_opt::emit_ta_invalidate(&mut out, &ctx.ta_plan, i);
                crate::num_opt::emit_glicm_invalidate(&mut out, &ctx.glicm_plan, i);
            }
            1
        }
        NewCell { src, .. } => {
            let regs: Vec<_> = code
                .iter()
                .take(12)
                .map_while(|i| match i.op {
                    NewCell { dst, src: s } if s == src && dst != src => Some(dst),
                    _ => None,
                })
                .collect();
            let n = regs.len();
            if n < 2 {
                return None;
            }
            writeln!(
                out,
                "    do {{ /* grouped capture cells */
        uint32_t off=vm->nursery_ptr, sv;
        if (vm->gc_stress || off>vm->nursery_end || {n}u*16u>vm->nursery_end-off ||
            !pack_sv_noalloc(r{src},&sv)) break;
        uint64_t cell[2]={{CELL_UPVAL_CELL,sv}};
        vm->nursery_ptr=off+{n}u*16u;"
            )
            .ok()?;
            for (i, r) in regs.iter().enumerate() {
                writeln!(
                    out,
                    "        memcpy(cage+off+{i}u*16u,cell,16); r{r}=PTAG_CELL|(off+{i}u*16u);"
                )
                .ok()?;
            }
            n - 1
        }
        _ => return None,
    };
    // A branch to the outer constructor still enters its original code.
    if !matches!(code[0].op, Construct { .. })
        && code[1..=span]
            .iter()
            .any(|i| ctx.fa.label_pcs.contains(&i.pc))
    {
        return None;
    }
    for j in 0..ctx.cse.num_slots {
        writeln!(out, "        _cse_hdr_{j}=0;").ok()?;
    }
    writeln!(out, "        goto scalar_done_{idx};\n    }} while (0);").ok()?;
    Some((out, span))
}

// Entry specializations run before normal bytecode emission.
pub(crate) fn argument_fold(out: &mut String, ctx: &EmitCtx<'_>) -> Option<usize> {
    recursive_entry::shared_instance(out, ctx);
    emit_fresh_spine(out, ctx);
    emit_short_fold(out, ctx)
}

// A descending fold over arguments that only builds fresh objects cannot
// expose either the arguments object or the partially constructed spine.
fn emit_fresh_spine(out: &mut String, ctx: &EmitCtx<'_>) {
    let fa = ctx.fa;
    if fa.insts.len() != 18
        || !fa.handlers.is_empty()
        || !ctx.hints.has_pair
        || fa.meta.flags != ibex_bc::FUNC_FLAG_NEEDS_ARGC
        || fa.meta.num_params != 0
    {
        return;
    }
    let ops: [_; 18] = std::array::from_fn(|i| fa.insts[i].op);
    let [
        NewRestArray {
            dst: rest,
            start: 0,
        },
        Mov { dst: copy, src },
        CallBuiltin {
            dst: args,
            bid: 502,
            base,
            argc: 1,
        },
        LoadNull(acc),
        Mov {
            dst: array,
            src: from,
        },
        GetLength { dst: len, obj },
        AddI8N {
            dst: index,
            src: l,
            imm: -1,
        },
        LoadZero(z),
        JLeN { a, b, target: body },
        Jmp { target: done },
        GetGlobalById {
            dst: ctor,
            ic,
            atom,
        },
        LoadUndef(tv),
        GetByVal {
            dst: head,
            obj: values,
            key,
        },
        Mov {
            dst: tail,
            src: last,
        },
        Construct {
            dst,
            base: c,
            argc: 2,
        },
        AddI8N {
            dst: next,
            src: old,
            imm: -1,
        },
        Jmp { target: back },
        Ret(result),
    ] = ops
    else {
        return;
    };
    if rest != src
        || copy != base
        || args == acc
        || args != from
        || array != obj
        || l != len
        || z != a
        || index != b
        || body != fa.insts[10].pc
        || done != fa.insts[17].pc
        || back != fa.insts[7].pc
        || ctor != c
        || tv != c + 1
        || head != c + 2
        || tail != c + 3
        || values != array
        || key != index
        || last != acc
        || dst != acc
        || next != index
        || old != index
        || result != acc
        || [array, acc].contains(&len)
        || array == acc
        || [array, acc].contains(&index)
        || [array, acc, index]
            .iter()
            .any(|r| *r == z || (c..=tail).contains(r))
    {
        return;
    }
    let prefix = ctx.prefix;
    let _ = writeln!(
        out,
        "    do {{ /* direct argument fold */
        uint32_t n=fp->argc;
        if (n>32u || budget<=2u*n || vm->fuel_remaining_u64!=UINT64_MAX ||
            vm->gc_stress || vm->aot_depth>=IBEX_AOT_MAX_DEPTH || fp+1>=vm->frames_end ||
            vm->reg_stack_end-(fp->regs+fp->num_regs)<24) break;
        const uint8_t *g=cage+vm->global_obj;
        uint64_t cv, value=ETAG_NULL;
        if (!inline_pic_get_own_props(cage,vm->global_obj,&ics[{ic}],&cv) &&
            !{prefix}_global_own_get(vm,cage,g,rd_u32(g+4),rd_u32(g)>>16,{atom}u,&cv)) break;
        uint32_t saved=vm->nursery_ptr,i=n;
        while (i) {{
            if (!{prefix}_pair(vm,cage,cv,fp->regs[i-1],value,&value)) break;
            --i;
        }}
        if (i) {{ vm->nursery_ptr=saved; break; }}
        budget-=2u*n; SAVE_BUDGET(); *out_ret=value; return DISPATCH_OK;
    }} while (0);"
    );
}

// No calls, inherited writes or external mutations may precede a later
// allocation miss in the argument fold.
pub(crate) fn pair(f: &crate::analyze::FuncAnalysis) -> bool {
    if f.meta.flags != 0 || f.meta.num_params != 2 || f.insts.len() != 4 || !f.handlers.is_empty() {
        return false;
    }
    let ops: [_; 4] = std::array::from_fn(|i| f.insts[i].op);
    matches!(ops,[LoadThis(t),PutById{obj:x,val:0,ic:0,..},PutById{obj:y,val:1,ic:1,..},RetUndef] if t>=2 && t==x && t==y)
}

pub(crate) fn pair_helper(
    out: &mut String,
    prefix: &str,
    analyses: &[Option<crate::analyze::FuncAnalysis>],
) {
    let mut cases = String::new();
    for f in analyses.iter().flatten().filter(|f| pair(f)) {
        let id = f.fn_id;
        let _ = writeln!(
            cases,
            "        case {id}u: matched=vm->funcs[{id}].aot_fn=={prefix}_fn_{id}; break;"
        );
    }
    if cases.is_empty() {
        return;
    }
    let _=writeln!(out,"static __attribute__((noinline,unused)) int {prefix}_pair(VmState *vm,uint8_t *cage,
        uint64_t cv,uint64_t head,uint64_t tail,uint64_t *result) {{
    uint32_t saved=vm->nursery_ptr,id; uint64_t inst;
    if (!{prefix}_try_alloc_ctor_inst(vm,cage,cv,&id,&inst)) return 0;
    int matched=0;
    switch(id) {{
{cases}        default: break;
    }}
    const Pic4 *p=vm->funcs[id].ics;
    uint8_t *o=cage+(uint32_t)inst;
    if (matched && p && (rd_u32(o)>>16)>=2u) {{
        const PicEntry *a=p[0].entries,*b=p[1].entries;
        uint32_t epoch=(vm->proto_epoch<<8)|PIC_ADD_INLINE,sv[2];
        if (a->shape_id==rd_u32(o+4) && a->kind_epoch==epoch && a->slot==0u &&
            a->aux_u32 && b->shape_id==a->aux_u32 && b->kind_epoch==epoch && b->slot==1u &&
            b->aux_u32 && try_pack_sv_fast(vm,cage,head,&sv[0]) && try_pack_sv_fast(vm,cage,tail,&sv[1])) {{
            memcpy(o+OFF_OBJ_SLOTS,sv,8); memcpy(o+4,&b->aux_u32,4);
            *result=inst; return 1;
        }}
    }}
    vm->nursery_ptr=saved;
    return 0;
}}");
}

// A right fold of two arguments executes just one call. Enter its ordinary
// call site with index zero, so a return or budget resume can only take the
// loop exit. No successor can subsequently read the elided arguments object.
fn emit_short_fold(out: &mut String, ctx: &EmitCtx<'_>) -> Option<usize> {
    let f = ctx.fa;
    if f.insts.len() != 21
        || ctx.frame_backed
        || f.meta.flags != ibex_bc::FUNC_FLAG_NEEDS_ARGC
        || f.meta.num_params != 0
        || !f.handlers.is_empty()
    {
        return None;
    }
    let ops: [_; 21] = std::array::from_fn(|i| f.insts[i].op);
    let [
        NewRestArray {
            dst: rest,
            start: 0,
        },
        Mov { dst: tmp, src },
        CallBuiltin {
            bid: 502,
            base,
            argc: 1,
            dst: array,
        },
        GetLength { dst: n, obj: o },
        JStrictNeqI8 {
            a,
            imm: 0,
            target: go,
        },
        LoadNull(z),
        Ret(zr),
        GetLength { dst: n1, obj: o1 },
        AddI8N {
            dst: k,
            src: l1,
            imm: -1,
        },
        GetByVal {
            dst: acc,
            obj: o2,
            key: key1,
        },
        GetLength { dst: n2, obj: o3 },
        AddI8N {
            dst: index,
            src: l2,
            imm: -2,
        },
        LoadZero(zero),
        JLeN {
            a: left,
            b: right,
            target: body,
        },
        Jmp { target: done },
        GetGlobalById {
            dst: callee,
            atom,
            ic,
        },
        GetByVal {
            dst: item,
            obj: o4,
            key: key2,
        },
        Call2 {
            dst,
            callee: cv,
            a0,
            a1,
        },
        AddI8N {
            dst: next,
            src: old,
            imm: -1,
        },
        Jmp { target: back },
        Ret(result),
    ] = ops
    else {
        return None;
    };
    if rest != src
        || tmp != base
        || n != a
        || z != zr
        || go != f.insts[7].pc
        || body != f.insts[15].pc
        || done != f.insts[20].pc
        || back != f.insts[12].pc
        || [o, o1, o2, o3, o4] != [array; 5]
        || n1 != l1
        || k != key1
        || n2 != l2
        || left != zero
        || [right, key2, old, next] != [index; 4]
        || callee != cv
        || item != a0
        || [dst, a1, result] != [acc; 3]
        || [n, n1, k, acc, n2, index, zero, callee, item].contains(&array)
        || [n2, index, zero, callee, item].contains(&acc)
        || [zero, callee, item].contains(&index)
        || item == callee
    {
        return None;
    }
    let prefix = ctx.prefix;
    writeln!(out,"    do {{ /* scalar argument fold */
        if(vm->gc_stress || vm->fuel_remaining_u64!=UINT64_MAX || fp->argc>2u) break;
        if(fp->argc<2u) {{ SAVE_BUDGET(); *out_ret=fp->argc ? fp->regs[0] : ETAG_NULL; return DISPATCH_OK; }}
        const uint8_t *g=cage+vm->global_obj;
        uint64_t fn;
        if(!inline_pic_get_own_props(cage,vm->global_obj,&ics[{ic}],&fn) &&
           !{prefix}_global_own_get(vm,cage,g,rd_u32(g+4),rd_u32(g)>>16,{atom}u,&fn)) break;
        r{callee}=fn; r{item}=fp->regs[0]; r{acc}=fp->regs[1]; r{index}=0;
        goto fold_call;
    }} while(0);").ok()?;
    Some(17)
}
