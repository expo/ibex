//! Batch checked byte comparisons and ASCII appends in the C11 backend.
use crate::{
    analyze::{DecodedOp::*, RegSet},
    emit::EmitCtx,
};
use std::fmt::Write;

/// @ref LLP 0004#ascii-prefix-loops — resume at the ordinary latch before exhausting fuel.
pub(crate) fn emit(out: &mut String, helpers: &mut String, ctx: &EmitCtx<'_>, top: usize) {
    let fa = ctx.fa;
    let Some(head) = fa.insts[top..].first_chunk::<7>() else {
        return;
    };
    let [
        IncDec {
            dst: old,
            old: index,
            delta: 0,
        },
        IncDec {
            dst: next,
            old: prev,
            delta: 1,
        },
        GetByVal {
            dst: byte,
            obj: bytes,
            key,
        },
        BitAndU16N {
            dst: masked,
            src,
            imm: 128,
        },
        JStrictNeqI8 {
            a: tested, imm: 0, ..
        },
        CallProp1 {
            dst: result,
            obj: units,
            atom,
            ic,
            a0,
        },
        Jmp { target: flush } | Jmp32 { target: flush },
    ] = head.each_ref().map(|inst| inst.op)
    else {
        return;
    };
    if (next, prev, key, src, tested, a0) != (index, old, old, byte, masked, byte)
        || !ctx
            .view
            .string_entry(atom.into())
            .is_some_and(|s| !s.is_two_byte && s.raw == b"push")
    {
        return;
    }
    let Some(&flush_idx) = fa.pc_to_idx.get(&flush) else {
        return;
    };
    let Some(check) = fa.insts[flush_idx..].first_chunk::<3>() else {
        return;
    };
    let [
        GetLength { dst: length, obj },
        Ge {
            dst: flag,
            a,
            b: threshold,
        },
        JFalse {
            cond,
            target: latch,
        },
    ] = check.each_ref().map(|inst| inst.op)
    else {
        return;
    };
    let Some(&latch_idx) = fa.pc_to_idx.get(&latch) else {
        return;
    };
    let (JLess {
        a: at,
        b: end,
        target,
    }
    | JLessN {
        a: at,
        b: end,
        target,
    }) = fa.insts[latch_idx].op
    else {
        return;
    };
    if (obj, a, cond, at, target) != (units, length, flag, index, head[0].pc)
        || flush_idx <= top + 6
        || latch_idx <= flush_idx + 2
    {
        return;
    }
    let mut fixed = RegSet::EMPTY;
    for reg in [index, end, units, bytes, threshold] {
        fixed.insert(reg);
    }
    if fixed.len() != 5
        || [old, byte, masked, result, length, flag]
            .iter()
            .any(|&r| fixed.contains(r) || fa.live_in[latch_idx].contains(r))
    {
        return;
    }
    // A masked value that overwrites the byte would also replace the argument to push.
    if masked == byte {
        return;
    }
    helpers.push_str(
        &include_str!("ascii_decode.c")
            .replace("RESOLVE_BYTES", &format!("{}_ta_hoist_resolve", ctx.prefix)),
    );
    let _ = writeln!(
        out,
        "    {{ uint32_t n = ibex_aot_append_ascii(vm, cage, r{bytes}, r{units}, r{index}, r{end}, r{threshold}, {atom}u, &ics[{ic}u], budget);"
    );
    let _ = writeln!(
        out,
        "      if (n) {{ r{index} = f64_to_u64(u64_to_f64(r{index}) + n); budget -= n - 1u; goto L_pc_{latch}; }} }}"
    );
}

// @ref LLP 0037.000#63 — advance two byte views to the first mismatch.
// Preserve the three temporary values too, even if a successor reads them.
pub(crate) fn compare_bytes(out: &mut String, ctx: &EmitCtx<'_>, top: usize) {
    let Some(ByteCompare {
        l,
        left,
        idx,
        addr,
        offset,
        r,
        right,
        limit,
        miss,
        done,
    }) = byte_compare(ctx.fa, top)
    else {
        return;
    };
    let p = ctx.prefix;
    writeln!(
        out,
        "    do {{
        /* Unsigned order rejects negative zero, other negatives, NaNs and tags. */
        const uint64_t max = f64_to_u64(2147483647.0);
        if (r{idx} > max || r{offset} > max || r{limit} > max || r{idx} >= r{limit}) break;
        double i = u64_to_f64(r{idx}), off = u64_to_f64(r{offset}), n = u64_to_f64(r{limit});
        uint32_t start = (uint32_t)i, base = (uint32_t)off, end = (uint32_t)n;
        if (i != start || off != base || n != end || budget <= end - start) break;
        uint8_t *a,*b;
        uint32_t len_a,len_b;
        uint16_t k_a,k_b;
        if (!{p}_ta_hoist_resolve(vm,cage,r{left},0,&a,&len_a,&k_a) ||
            (k_a != 0 && k_a != 2) || end > len_a ||
            !{p}_ta_hoist_resolve(vm,cage,r{right},0,&b,&len_b,&k_b) ||
            (k_b != 0 && k_b != 2) || base + end > len_b) break;
        uint32_t j = start;
        while (a[j] == b[base+j] && j+1u < end) ++j;
        int same = a[j] == b[base+j];
        r{l} = f64_to_u64((double)a[j]);
        r{addr} = f64_to_u64((double)(base+j));
        r{r} = f64_to_u64((double)b[base+j]);
        r{idx} = f64_to_u64((double)(j+same));
        budget -= j-start;"
    )
    .unwrap();
    for slot in 0..ctx.cse.num_slots {
        writeln!(out, "        _cse_hdr_{slot} = 0u;").unwrap();
    }
    writeln!(
        out,
        "        if (same) goto L_pc_{done};\n        goto L_pc_{miss};\n    }} while (0);"
    )
    .unwrap();
}

// @ref LLP 0037.000#86 — both lowering paths consume the same checked data flow.
pub(crate) struct ByteCompare {
    pub(crate) l: u8,
    pub(crate) left: u8,
    pub(crate) idx: u8,
    pub(crate) addr: u8,
    pub(crate) offset: u8,
    pub(crate) r: u8,
    pub(crate) right: u8,
    pub(crate) limit: u8,
    pub(crate) miss: usize,
    pub(crate) done: usize,
}

pub(crate) fn byte_compare(fa: &crate::analyze::FuncAnalysis, top: usize) -> Option<ByteCompare> {
    let ops = fa.insts[top..].first_chunk::<7>()?;
    let [
        GetByVal {
            dst: l,
            obj: left,
            key: idx,
        },
        Add {
            dst: addr,
            a: offset,
            b: step,
        },
        GetByVal {
            dst: r,
            obj: right,
            key,
        },
        JStrictEq {
            a,
            b,
            target: equal,
        },
        Jmp { target: miss },
        IncAndJLessN {
            ra,
            rb: limit,
            target: head,
        },
        Jmp { target: done },
    ] = ops.each_ref().map(|i| i.op)
    else {
        return None;
    };
    let mut regs = RegSet::EMPTY;
    for reg in [l, left, idx, addr, offset, r, right, limit] {
        if regs.contains(reg) {
            return None;
        }
        regs.insert(reg);
    }
    if (step, key, a, b, ra) != (idx, addr, l, r, idx)
        || head != ops[0].pc
        || equal != ops[5].pc
        || miss <= ops[6].pc
        || done <= ops[6].pc
    {
        return None;
    }
    Some(ByteCompare {
        l,
        left,
        idx,
        addr,
        offset,
        r,
        right,
        limit,
        miss,
        done,
    })
}
