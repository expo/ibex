//! @ref LLP 0037.000#80 — initialize escaping bindings from a checked stack pop.
use crate::IcFeedbackKind;
use crate::analyze::{DecodedOp::*, RegSet};
use crate::emit::EmitCtx;
use std::fmt::Write;

pub(super) fn emit(out: &mut String, ctx: &EmitCtx<'_>, index: usize) -> Option<usize> {
    let f = ctx.fa;
    let profile = ctx.feedback?;
    let insts = &f.insts;
    let LoadUndef(record) = insts[index].op else {
        return None;
    };
    if !f.has_loops {
        return None;
    }
    let mut i = index + 1;
    let mut cells = Vec::new();
    let mut reserved = RegSet::EMPTY;
    reserved.insert(record);
    while let NewCell { dst, src } = insts.get(i)?.op {
        if src != record || reserved.contains(dst) || cells.len() == 8 {
            return None;
        }
        reserved.insert(dst);
        cells.push(dst);
        i += 1;
    }
    let n = cells.len();
    let CallProp0 {
        dst,
        obj: stack,
        ic: method,
        ..
    } = insts.get(i)?.op
    else {
        return None;
    };
    if n < 2
        || dst != record
        || reserved.contains(stack)
        || insts.get(i + 1)?.op != (RequireObject { src: record })
    {
        return None;
    }
    reserved.insert(stack);
    i += 2;
    let mut loads = Vec::new();
    for &target in &cells {
        let GetById { dst, obj, ic, .. } = insts.get(i)?.op else {
            return None;
        };
        if obj != record
            || reserved.contains(dst)
            || insts.get(i + 1)?.op
                != (StoreCell {
                    cell: target,
                    val: dst,
                })
            || !matches!(
                ctx.cell_cache.store_action[i + 1],
                crate::num_opt::CellStoreAction::Keep
            )
            || profile.ic_kind(f.fn_id, ic)? != IcFeedbackKind::MonoOwnInline
        {
            return None;
        }
        loads.push((dst, ic));
        i += 2;
    }
    let next = insts.get(i)?.pc;
    if insts[index + 1..i]
        .iter()
        .any(|j| f.cfg_label_pcs.contains(&j.pc))
        || !crate::emit::loop_fast::distinct_sites(f)
    {
        return None;
    }

    // As in pop_array_element, the last element must already exist. Keep
    // the real object and its packed slots alive until every read succeeds.
    writeln!(out,"    do {{ /* captured pop */
        uint32_t mark=vm->nursery_ptr;
        if (vm->gc_stress || (uint64_t)mark+{n}u*SIZE_UPVAL_CELL+16u>vm->nursery_end ||
            (r{stack}&PTAG_MASK)!=PTAG_OBJECT || fp+1>=vm->frames_end ||
            vm->aot_depth>=IBEX_AOT_MAX_DEPTH) break;
        uint8_t *arr=cage+(uint32_t)r{stack};
        uint32_t meta=rd_u32(arr);
        if ((meta&(255u|FLAG_FROZEN|FLAG_ARRAY_HAS_INDEX_PROPS))!=CELL_ARRAY || meta>>16!=1u) break;
        uint32_t len=rd_u32(arr+OFF_HDR_EXTRA), st=rd_u32(arr+OFF_ARR_STORAGE);
        uint64_t method;
        if (!len || !st || rd_u32(arr+OFF_ARR_PROPS) || rd_u32(arr+OFF_ARR_PROTO)!=vm->array_proto ||
            !inline_pic_get_proto_synth(vm,cage,SYNTH_SHAPE_ARRAY,&ics[{method}],&method) ||
            (method&PTAG_MASK)!=PTAG_OBJECT) break;
        const uint8_t *fn=cage+(uint32_t)method;
        if ((rd_u32(fn)&(255u|FLAG_NF_BOUND_PTR))!=CELL_NATIVE_FN ||
            rd_u32(fn+OFF_HDR_EXTRA)!=BID_ARRAY_POP || rd_u32(fn+OFF_NF_BOUND_CAP)) break;
        uint8_t *data=cage+st;
        if (len>rd_u32(data+OFF_SVA_LEN) || len>rd_u32(data+OFF_HDR_EXTRA)) break;
        --len;
        uint8_t *last=data+OFF_SVA_SLOTS+4u*(size_t)len;
        uint32_t row=rd_u32(last);
        if (!row || (row&STAG_MASK)!=STAG_OBJECT || cage[row]!=CELL_OBJECT) break;
        uint32_t shape=rd_u32(cage+row+OFF_HDR_EXTRA), cap=rd_u32(cage+row)>>16;
        if (!shape) break;").unwrap();
    for (j, (_, ic)) in loads.iter().enumerate() {
        writeln!(out,"        const PicEntry *e{j}=ics[{ic}].entries;
        if (e{j}->shape_id!=shape || (uint8_t)e{j}->kind_epoch!=PIC_OWN_INLINE || e{j}->slot>=cap) break;
        uint32_t v{j}=rd_u32(cage+row+OFF_OBJ_SLOTS+4u*e{j}->slot);
        if (v{j}==SV_EMPTY || (v{j}&STAG_MASK)==STAG_BOXED_DOUBLE) break;").unwrap();
    }
    // All mutations below are infallible. Each captured variable needs a
    // distinct real cell even if two fields currently have the same value.
    writeln!(
        out,
        "        vm->nursery_ptr=mark+{n}u*SIZE_UPVAL_CELL;
        uint32_t empty=SV_EMPTY;
        memcpy(last,&empty,4);
        memcpy(data+OFF_SVA_LEN,&len,4);
        memcpy(arr+OFF_HDR_EXTRA,&len,4);
        r{record}=PTAG_OBJECT|row;"
    )
    .unwrap();
    for (j, (&cell, (dst, _))) in cells.iter().zip(loads).enumerate() {
        writeln!(
            out,
            "        {{ uint64_t init[2]={{CELL_UPVAL_CELL,v{j}}};
          uint32_t addr=mark+{j}u*SIZE_UPVAL_CELL;
          memcpy(cage+addr,init,sizeof(init));
          r{cell}=PTAG_CELL|addr; r{dst}=unpack_sv(cage,v{j}); }}"
        )
        .unwrap();
    }
    ctx.reset_after_region(out);
    writeln!(out, "        goto literal_end_{next};\n    }} while (0);").unwrap();
    Some(i)
}
