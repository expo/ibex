//! @ref LLP 0037.000#243 — take a pure run within a loop. Leave
//! the delimiter, any coercion and the last tick to ordinary control flow.
use super::*;
use crate::emit::EmitCtx;

pub(crate) fn emit(
    out: &mut String,
    helpers: &mut String,
    ctx: &EmitCtx<'_>,
    top: usize,
    joins: &mut std::collections::BTreeSet<usize>,
) -> Option<()> {
    use DecodedOp::*;
    let f = ctx.fa;
    let test = &f.insts[top];
    let (JLess {
        a: index,
        b: limit,
        target,
    }
    | JLessN {
        a: index,
        b: limit,
        target,
    }) = test.op
    else {
        return None;
    };
    if !f.needs_cage
        || !f.needs_budget
        || target <= test.pc
        || std::env::var("IBEX_AOT_IBEX4_TEXT_SPANS").as_deref() != Ok("scan")
    {
        return None;
    }
    let at = *f.pc_to_idx.get(&target)?;
    let [read, literal, branch, ..] = &f.insts[at..] else {
        return None;
    };
    let GetByVal {
        dst: unit,
        obj: text,
        key,
    } = read.op
    else {
        return None;
    };
    let LoadStr { dst: word, sid } = literal.op else {
        return None;
    };
    let token = ctx.view.string_entry(sid)?;
    if key != index || token.is_two_byte || token.raw.len() != 1 || unit == word {
        return None;
    }
    let (a, b, body, stop) = match branch.op {
        JStrictNeq { a, b, target } if target > branch.pc => {
            (a, b, *f.pc_to_idx.get(&target)?, at + 3)
        }
        JStrictEq { a, b, target } if target > branch.pc => {
            (a, b, at + 3, *f.pc_to_idx.get(&target)?)
        }
        _ => return None,
    };
    if (a, b) != (unit, word) && (b, a) != (unit, word) {
        return None;
    }
    let (piece, add) = match f.insts.get(body)?.op {
        GetByVal { dst, obj, key } if obj == text && key == index => (dst, body + 1),
        _ => (unit, body),
    };
    let [plus, step, back, ..] = &f.insts[add..] else {
        return None;
    };
    let Add { dst: sum, a, b } = plus.op else {
        return None;
    };
    if a != sum || b != piece {
        return None;
    }
    match step.op {
        IncDec { dst, old, delta: 1 } if dst == index && old == index => {}
        AddI8N { dst, src, imm: 1 } if dst == index && src == index => {}
        _ => return None,
    }
    if !matches!(back.op,Jmp{target}|Jmp32{target} if target==test.pc) {
        return None;
    }
    let mut live = RegSet::EMPTY;
    for r in [sum, text, index, limit] {
        if live.contains(r) {
            return None;
        }
        live.insert(r);
    }
    // A temporary may hold the previous iteration's input to a later
    // branch. It must be dead along every incoming edge at the header.
    for r in [word, unit, piece] {
        if live.contains(r) || f.live_in[top].contains(r) {
            return None;
        }
    }
    helpers.push_str(include_str!("span.c"));
    let delimiter = token.raw[0];
    writeln!(out,"    {{ uint64_t _sum; uint32_t _span=ib4_span(vm,cage,r{text},r{index},r{limit},r{sum},{delimiter}u,budget,&_sum);").unwrap();
    out.push_str("      uint32_t _n=_span&~IB4_TEXT_STOP;\n");
    writeln!(
        out,
        "      if (_n) {{ r{sum}=_sum; r{index}=f64_to_u64(u64_to_f64(r{index})+_n); budget-=_n; }}"
    )
    .unwrap();
    // Skip the original test only when neither intermediate can be
    // observed by the delimiter arm. A zero-length hit preserves -0.
    if let Some(live) = f.live_in.get(stop)
        && !live.contains(word)
        && !live.contains(unit)
    {
        joins.insert(stop);
        writeln!(out, "      if (_span&IB4_TEXT_STOP) goto text_stop_{stop};").unwrap();
    }
    out.push_str("    }\n");
    Some(())
}
