//! @ref LLP 0004#indexed-array-loops — reserve the last backedge for ordinary dispatch
use crate::analyze::{DecodedOp, FuncAnalysis, RegSet, op_use_def};
use ibex_bc::interval_search::{Search, recognize};
use std::fmt::Write;

pub fn emit(out: &mut String, helpers: &mut String, fa: &FuncAnalysis, idx: usize) -> Option<()> {
    let test = &fa.insts[idx];
    if !matches!(test.op, DecodedOp::JLess { .. }) {
        return None;
    }
    let body = fa.insts.get(idx.checked_sub(18)?..idx)?;
    let Search {
        array,
        needle,
        lo,
        hi,
        exit,
        temps,
    } = recognize(
        test.pc,
        test.len,
        test.op,
        std::array::from_fn(|i| (body[i].pc, body[i].op)),
    )?;
    let live = fa.live_in[idx].union(fa.live_in_at_pc(exit));
    if temps.into_iter().any(|reg| live.contains(reg)) {
        return None;
    }

    helpers.push_str(include_str!("../../ibex-vm/src/dispatch_interval.h"));
    writeln!(
        out,
        "    if (ibex_interval_search(vm, cage, r{array}, r{needle}, &r{lo}, &r{hi}, &budget, NULL, NULL, 0) == 2) goto L_pc_{exit};"
    ).ok()
}

// @ref LLP 0037.000.000#3 — one proof for a physical or a logical
// frame. Only the register names, fuel owner and success label differ.
pub(crate) fn lower(out: &mut String, fa: &FuncAnalysis, idx: usize) -> Option<()> {
    use DecodedOp::*;
    let (lo, hi, start, typed) = match fa.insts[idx].op {
        JLess { a, b, target } => (a, b, target, false),
        JLessN { a, b, target } => (a, b, target, true),
        _ => return None,
    };
    let n = if typed { 16 } else { 18 };
    let body = fa.insts.get(idx.checked_sub(n)?..idx)?;
    if body[0].pc != start {
        return None;
    }
    let jump = |i: usize, pc| body[i].op.jump_target() == Some(pc);
    let top = fa.insts[idx].pc;
    let exit = top + fa.insts[idx].len;
    // The typed form folds both "mid + 1" operations into AddI8N.
    // Use actual instruction indices for all targets and live definitions.
    let difference = match body[0].op {
        Sub { dst, a, b } if !typed && (a, b) == (hi, lo) => dst,
        SubN { dst, a, b } if typed && (a, b) == (hi, lo) => dst,
        _ => return None,
    };
    let ShrI8 {
        dst: half,
        src,
        imm: 1,
    } = body[1].op
    else {
        return None;
    };
    if src != difference {
        return None;
    }
    let mid = match body[2].op {
        Add { dst, a, b } if !typed && (a, b) == (lo, half) => dst,
        AddN { dst, a, b } if typed && (a, b) == (lo, half) => dst,
        _ => return None,
    };
    let GetByVal {
        dst: first,
        obj: array,
        key,
    } = body[3].op
    else {
        return None;
    };
    let JLess {
        a: needle,
        b: value,
        ..
    } = body[4].op
    else {
        return None;
    };
    let increment = |i: usize| match body[i].op {
        AddI8N { dst, src, imm: 1 } if typed && src == mid => Some(dst),
        Add { dst, a, b }
            if !typed && a == mid && matches!(body[i-1].op,LoadI8 {dst,imm:1} if dst==b) =>
        {
            Some(dst)
        }
        _ => None,
    };
    let second_idx = if typed { 9 } else { 10 };
    let next = increment(second_idx - 1)?;
    let GetByVal {
        dst: second,
        obj,
        key: index,
    } = body[second_idx].op
    else {
        return None;
    };
    let Ge {
        dst: condition,
        a,
        b,
    } = body[second_idx + 1].op
    else {
        return None;
    };
    if key != mid
        || value != first
        || obj != array
        || index != next
        || a != needle
        || b != second
        || increment(n - 4)? != lo
        || !matches!(body[6].op, AddI8N {dst,src,imm:-1} if dst==hi && src==mid)
        || !matches!(body[second_idx+2].op, JFalse {cond,..} if cond==condition)
        || !matches!(body[n-2].op, Mov {dst,src} if dst==lo && src==mid)
        || ![5, 7, n - 3, n - 1]
            .iter()
            .all(|&i| matches!(body[i].op, Jmp { .. }))
        || !jump(4, body[6].pc)
        || !jump(5, body[8].pc)
        || !jump(7, top)
        || !jump(second_idx + 2, body[n - 2].pc)
        || !jump(n - 3, top)
        || !jump(n - 1, exit)
    {
        return None;
    }

    // The scalar loop carries only the endpoints. Live temporaries at either
    // exit or the ordinary backedge require the original instructions.
    let mut carried = RegSet::EMPTY;
    for reg in [array, needle, lo, hi, mid] {
        if carried.contains(reg) {
            return None;
        }
        carried.insert(reg);
    }
    let mut temporaries = RegSet::EMPTY;
    for (i, inst) in body.iter().enumerate() {
        if matches!(i, 2 | 6) || i == n - 4 || i == n - 2 {
            continue;
        }
        let (_, defs) = op_use_def(inst.op, fa.meta.num_regs);
        temporaries.union_with(defs);
    }
    if !carried.intersect(temporaries).is_empty() {
        return None;
    }
    temporaries.insert(mid);
    let live = fa.live_in[idx].union(fa.live_in_at_pc(exit));
    if !live.intersect(temporaries).is_empty() {
        return None;
    }

    writeln!(out, "    do {{
        if ((*left) <= 1u || vm->gc_stress || v{needle} >= FIRST_TAG_BITS ||
            v{lo} == UINT64_C(0x8000000000000000) ||
            (v{array} & PTAG_MASK) != PTAG_OBJECT) break;
        const uint8_t *array = c + (uint32_t)v{array};
        uint32_t header = rd_u32(array);
        if ((header & (255u | FLAG_ARRAY_HAS_INDEX_PROPS)) != CELL_ARRAY || (header >> 16) != 0u) break;
        uint32_t storage = rd_u32(array + 12);
        if (!storage) break;
        double lower = u64_to_f64(v{lo}), upper = u64_to_f64(v{hi});
        if (!(lower >= 0 && lower < upper && upper <= 1073741823 &&
              upper + 1 < rd_u32(array + 4) && upper + 1 < rd_u32(c + storage + 8) &&
              lower == (int32_t)lower && upper == (int32_t)upper)) break;
        int32_t lo = (int32_t)lower, hi = (int32_t)upper;
        const uint8_t *data = c + storage + 16;
        const double key = u64_to_f64(v{needle});
        while (lo < hi && (*left) > 1u) {{
            int32_t mid = lo + ((hi - lo) >> 1);
            double value;
            --(*left);
            memcpy(&value, data + (size_t)mid * 8, 8);
            if (key < value) hi = mid - 1;
            else {{
                memcpy(&value, data + (size_t)(mid + 1) * 8, 8);
                if (key >= value) lo = mid + 1;
                else {{ v{lo} = f64_to_u64((double)mid); v{hi} = f64_to_u64((double)hi); goto at_{exit}; }}
            }}
        }}
        v{lo} = f64_to_u64((double)lo);
        v{hi} = f64_to_u64((double)hi);
    }} while (0);").ok()
}
