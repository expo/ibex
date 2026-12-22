//! @ref LLP 0037.000#64 — a proven negative string predicate skips one callback frame.
use crate::analyze::{DecodedOp::*, FuncAnalysis};

// The untaken arm may contain arbitrary JavaScript. A positive answer always takes the real entry.
fn candidate(f: &FuncAnalysis, view: &ibex_bc::ModuleView<'_>) -> Option<String> {
    if f.meta.flags & !(ibex_bc::FUNC_FLAG_NON_CONSTRUCTOR | ibex_bc::FUNC_FLAG_NO_PROTOTYPE) != 0 {
        return None;
    }
    let mut code = f.insts.iter().map(|i| i.op).peekable();
    if matches!(code.peek(), Some(GetUpvals { dst: 1.., .. })) {
        code.next();
    }
    if !matches!(code.next()?, RequireObject { src: 0 }) {
        return None;
    }
    let GetById {
        dst: node,
        obj: 0,
        atom: a,
        ic: i,
    } = code.next()?
    else {
        return None;
    };
    let GetById {
        dst: text,
        obj,
        atom: b,
        ic: j,
    } = code.next()?
    else {
        return None;
    };
    let LoadStr { dst: arg, sid } = code.next()? else {
        return None;
    };
    let CallProp1 {
        dst,
        obj: recv,
        a0,
        atom,
        ic: k,
    } = code.next()?
    else {
        return None;
    };
    let JFalse { cond, target } = code.next()? else {
        return None;
    };
    if obj != node
        || recv != text
        || arg == text
        || a0 != arg
        || cond != dst
        || !matches!(f.insts.get(*f.pc_to_idx.get(&target)?)?.op, RetUndef)
        || !crate::emit::loop_fast::distinct_sites(f)
    {
        return None;
    }
    let method = view.string_entry(u32::from(atom))?;
    let word = view.string_entry(sid)?;
    if method.is_two_byte
        || method.raw != b"startsWith"
        || word.is_two_byte
        || !word.raw.is_ascii()
        || !(1..=8).contains(&word.raw.len())
    {
        return None;
    }
    let bytes = word
        .raw
        .iter()
        .map(u8::to_string)
        .collect::<Vec<_>>()
        .join(",");
    let id = f.fn_id;
    let size = f.meta.num_regs.max(4);
    Some(format!(
        "case {id}u: ticks = ibex_reject_prefix(vm, fp, roots[0], budget, {id}u, {size}u, {a}u, {b}u, {i}u, {j}u, {k}u, {sid}u, (const uint8_t[]){{{bytes}}}, {}u); break;\n",
        word.raw.len()
    ))
}

pub(super) fn generate(
    helpers: &mut String,
    module: &crate::PreparedModule<'_>,
) -> (String, &'static str) {
    let mut cases = String::new();
    for f in module.analyses.iter().flatten() {
        if module.compiled[f.fn_id as usize]
            && let Some(line) = candidate(f, &module.view)
        {
            cases.push_str(&line);
        }
    }
    if cases.is_empty() {
        return (cases, "");
    }
    helpers.push_str(include_str!("reject.c"));
    (
        format!(
            r#"
            uint32_t ticks = 0;
            switch (rd_u32(heap + (uint32_t)cv + OFF_HDR_EXTRA)) {{
                {cases}
            }}
            if (ticks) {{ budget -= ticks; goto callback_backedge; }}"#
        ),
        "callback_backedge: ;",
    )
}
