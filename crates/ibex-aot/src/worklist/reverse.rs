//! @ref LLP 0037.000#79 — commit complete reverse record pushes at the real loop header.
use crate::IcFeedbackKind;
use crate::analyze::{DecodedOp::*, RegSet, Start};
use crate::emit::EmitCtx;
use std::fmt::Write;

pub(crate) fn emit(out: &mut String, helpers: &mut String, ctx: &EmitCtx<'_>, top: usize) {
    if let Some(code) = plan(ctx, top) {
        helpers.push_str(include_str!("../worklist.c"));
        helpers.push_str(PUSH);
        out.push_str(&code);
    }
}

fn plan(ctx: &EmitCtx<'_>, top: usize) -> Option<String> {
    let f = ctx.fa;
    let ops = &f.insts[top..];
    let LoadZero(zero) = ops[0].op else {
        return None;
    };
    let JLeN {
        a,
        b: index,
        target,
    } = ops.get(1)?.op
    else {
        return None;
    };
    let GetById {
        dst: method,
        obj: stack,
        ic,
        atom,
    } = ops.get(3)?.op
    else {
        return None;
    };
    if f.start != Start::Entry
        || a != zero
        || target != ops[3].pc
        || !matches!(ops[2].op, Jmp { .. } | Jmp32 { .. })
        || !matches!(
            ctx.ic_kind(ic),
            Some(IcFeedbackKind::NonObjOrOther | IcFeedbackKind::MonoProtoInline)
        )
        || ctx.view.string_entry(atom.into())?.raw != b"push"
        || !crate::emit::loop_fast::distinct_sites(f)
    {
        return None;
    }

    // Captures and ordinary input registers are fixed for this effect-free
    // prefix only. A getter on the next item can replace any of them.
    let mut loads = Vec::new();
    let mut j = 4;
    while let LoadCell { dst, cell } = ops.get(j)?.op {
        if loads.len() == 8 || ctx.cell_cache.forwarded_load[top + j] {
            return None;
        }
        loads.push((dst, cell));
        j += 1;
    }
    let GetByVal {
        dst: item,
        obj: source,
        key,
    } = ops[j].op
    else {
        return None;
    };
    let NewObjectWithBuffer { dst: record, tid } = ops.get(j + 1)?.op else {
        return None;
    };
    j += 2;
    let mut fields = Vec::new();
    while let PutOwnBySlot { obj, slot, val } = ops.get(j)?.op {
        if fields.len() == 8 || obj != record || usize::from(slot) != fields.len() {
            return None;
        }
        fields.push(val);
        j += 1;
    }
    let CallThis1 {
        dst: result,
        callee,
        this_r,
        a0,
    } = ops[j].op
    else {
        return None;
    };
    if key != index
        || this_r != stack
        || callee != method
        || a0 != record
        || ops.get(j + 1)?.op
            != (AddI8N {
                dst: index,
                src: index,
                imm: -1,
            })
        || !matches!(ops.get(j + 2)?.op, Jmp { target } | Jmp32 { target } if target == ops[0].pc)
    {
        return None;
    }

    // All written registers are distinct. Only a LoadCell output can
    // supply the indexed source or an invariant field from within the loop.
    let mut written = RegSet::EMPTY;
    for r in [index, zero, method, item, record, result]
        .into_iter()
        .chain(loads.iter().map(|&(r, _)| r))
    {
        if written.contains(r) {
            return None;
        }
        written.insert(r);
    }
    let input =
        |r| !written.contains(r) && f.live_in[top].contains(r) && !ctx.lazy.contains_key(&r);
    if !input(stack)
        || loads.iter().any(|&(_, cell)| !input(cell))
        || !f.live_in[top].contains(index)
    {
        return None;
    }
    let value = |r| {
        if loads.iter().any(|&(dst, _)| dst == r) {
            Some(format!("v{r}"))
        } else {
            input(r).then(|| format!("r{r}"))
        }
    };
    let source = value(source)?;
    let count = fields.len();
    let mut dynamic = None;
    let mut s = format!("    do {{
        if (budget <= 1u || vm->gc_stress || fp + 1 >= vm->frames_end || vm->aot_depth >= IBEX_AOT_MAX_DEPTH) break;
        uint32_t fields[{count}]; WlReverse last;\n");
    for &(dst, cell) in &loads {
        writeln!(s, "        uint64_t v{dst} = unpack_sv(cage, rd_u32(cage + (uint32_t)r{cell} + OFF_UPVAL_VALUE));").ok()?;
    }
    for (i, r) in fields.into_iter().enumerate() {
        if r == item {
            if dynamic.replace(i).is_some() {
                return None;
            }
        } else {
            let v = value(r)?;
            writeln!(
                s,
                "        if ({v} == ETAG_EMPTY || !pack_sv_noalloc({v}, fields + {i})) break;"
            )
            .ok()?;
        }
    }
    let dynamic = dynamic?;
    writeln!(s,"        if (!wl_reverse_push(vm, r{stack}, {source}, r{index}, ics + {ic}, {tid}u, fields, {count}u, {dynamic}u, budget, &last)) break;
        r{zero} = UINT64_C(0); r{method} = last.method; r{item} = last.item;
        r{record} = last.record; r{result} = f64_to_u64((double)last.length);
        r{index} = f64_to_u64(u64_to_f64(r{index}) - (double)last.done);
        budget -= last.done;").ok()?;
    for &(dst, _) in &loads {
        writeln!(s, "        r{dst} = v{dst};").ok()?;
    }
    ctx.reset_after_region(&mut s);
    s.push_str("    } while (0);\n");
    Some(s)
}

const PUSH: &str = r#"
#ifndef IBEX_WL_REVERSE
#define IBEX_WL_REVERSE
typedef struct { uint64_t method, item, record; uint32_t done, length; } WlReverse;
IBEX_ALWAYS_INLINE int wl_reverse_push(VmState *vm, uint64_t stack, uint64_t source, uint64_t key,
    const Pic4 *ic, uint16_t tid, uint32_t *fields, uint16_t count, uint16_t dynamic,
    uint32_t budget, WlReverse *last) {
    double start = u64_to_f64(key);
    if (!(start >= 0.0 && start <= 2147483647.0) || (double)(uint32_t)start != start ||
        !WL_TAG(stack, PTAG_OBJECT) || !WL_TAG(source, PTAG_OBJECT) || stack == source ||
        vm->array_push_clean_epoch != vm->proto_epoch) return 0;
    uint8_t *cage = vm->cage_base, *a = cage + (uint32_t)stack;
    const uint8_t *b = cage + (uint32_t)source;
    uint32_t ma = rd_u32(a), mb = rd_u32(b);
    if ((ma & (255u | FLAG_ARRAY_HAS_INDEX_PROPS | FLAG_FROZEN)) != CELL_ARRAY ||
        (ma >> 16) != 1u || rd_u32(a + OFF_ARR_PROTO) != vm->array_proto ||
        rd_u32(a + OFF_ARR_PROPS) || !wl_array_method(vm, ic, BID_ARRAY_PUSH, &last->method) ||
        (mb & (255u | FLAG_ARRAY_HAS_INDEX_PROPS)) != CELL_ARRAY ||
        ((mb >> 16) != 1u && (mb >> 16) != 2u)) return 0;
    uint32_t dst = rd_u32(a + OFF_ARR_STORAGE), src = rd_u32(b + OFF_ARR_STORAGE);
    if (!dst || !src || dst == src || cage[dst] != CELL_SV_ARRAY || cage[src] != CELL_SV_ARRAY) return 0;
    uint8_t *store = cage + dst;
    const uint8_t *items = cage + src;
    uint32_t n = rd_u32(a + OFF_HDR_EXTRA), pos = (uint32_t)start, cap = rd_u32(store + OFF_HDR_EXTRA);
    if (n != rd_u32(store + OFF_SVA_LEN) || n >= cap || pos >= rd_u32(b + OFF_HDR_EXTRA) ||
        pos >= rd_u32(items + OFF_SVA_LEN) || pos >= rd_u32(items + OFF_HDR_EXTRA)) return 0;
    /* The first old-to-young store can exhaust the remembered set. Leave
       that push to dispatch, then retry with the newly remembered owner. */
    if (dst - vm->nursery_start >= vm->nursery_size && !(rd_u32(store) & FLAG_REMEMBERED)) return 0;
    uint32_t done = 0;
    while (done <= pos && n < cap && done < 256u && done + 1u < budget) {
        uint32_t sv = rd_u32(items + OFF_SVA_SLOTS + (size_t)(pos - done) * 4u);
        /* Reusing a number box would skip an allocation the literal needs. */
        if (sv == SV_EMPTY || (sv & STAG_MASK) == STAG_BOXED_DOUBLE || (sv & STAG_MASK) == STAG_CELL) break;
        fields[dynamic] = sv;
        uint64_t row;
        if (!inline_new_object_buf_prefix(vm, cage, tid, fields, count, &row)) break;
        uint32_t packed = (uint32_t)row | STAG_OBJECT;
        memcpy(store + OFF_SVA_SLOTS + (size_t)n * 4u, &packed, 4);
        check_write_barrier(vm, cage, dst, packed);
        last->record = row;
        last->item = unpack_sv(cage, sv);
        ++done;
        ++n;
    }
    if (!done) return 0;
    memcpy(store + OFF_SVA_LEN, &n, 4);
    memcpy(a + OFF_HDR_EXTRA, &n, 4);
    last->length = n;
    last->done = done;
    return 1;
}
#endif
"#;
