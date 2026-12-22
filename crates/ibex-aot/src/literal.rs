//! Literal branches, fresh object initialization, and short string addition.

mod builder;
mod record;
mod pop;
pub(crate) mod search;
use crate::analyze::{DecodedOp, FuncAnalysis};
use ibex_bc::ModuleView;
use std::fmt::Write;

/// @ref LLP 0004#literal-initialization-and-string-addition — empty array layout.
pub(crate) fn array_allocation(
    view: &ModuleView<'_>,
    fa: &FuncAnalysis,
    i: usize,
    dst: u8,
    tid: u16,
) -> String {
    // The chosen backing is a storage hint. Any alias or reassignment still
    // sees a complete array and every push guards its current representation.
    if view.arr_template_bounded(tid, 0).is_some() {
        for inst in fa.insts[i + 1..].iter().take(48) {
            let (uses, defs) = crate::analyze::op_use_def(inst.op, fa.meta.num_regs);
            if uses.contains(dst) || defs.contains(dst) {
                if let DecodedOp::GetById { obj, atom, .. } | DecodedOp::CallProp1 { obj, atom, .. } =
                    inst.op
                    && obj == dst
                    && crate::closed_world::name(view, atom.into()) == Some(b"push")
                {
                    return "aot_new_tagged_array(vm, cage, &_r)".into();
                }
                break;
            }
        }
    }
    format!("ibex_aot_try_new_array_buf(vm, cage, {tid}u, &_r)")
}

pub(crate) fn new_array(cap: u16) -> String {
    if cap == 1 {
        "aot_new_tagged_array(vm, cage, &_r)".into()
    } else {
        format!("ibex_aot_try_new_array(vm, cage, {}u, &_r)", cap.max(4))
    }
}

// @ref LLP 0004#literal-initialization-and-string-addition — expose the tail size to LLVM.
// Mirror ensure_obj_template. A different runtime layout fails the guard before allocation.
fn template_capacity(view: &ModuleView<'_>, tid: u16) -> Option<usize> {
    Some(view.obj_template(tid)?.len().max(4))
}

/// @ref LLP 0004#literal-initialization-and-string-addition — template slots
/// follow the default data-property transitions in ensure_obj_template.
/// Keep below DICT_PROPERTY_THRESHOLD and reject duplicate names by content,
/// even if different string table indices denote the same property.
pub(crate) fn layout(view: &ModuleView<'_>, tid: u16) -> Option<Vec<u32>> {
    let entries = view.obj_template(tid)?;
    if entries.len() > 32 {
        return None;
    }
    let mut seen = std::collections::BTreeSet::new();
    let mut ids = Vec::with_capacity(entries.len());
    for (id, _) in entries {
        let key = view.string_entry(id)?;
        if key.is_two_byte
            || !key.raw.is_ascii()
            || key.raw == b"__proto__"
            || key.raw.iter().all(u8::is_ascii_digit)
            || !seen.insert(key.raw)
        {
            return None;
        }
        ids.push(id);
    }
    Some(ids)
}

/// @ref LLP 0031.009#revised-experiment — specialize the comparison, retaining LoadStr's
/// allocation, failure and GC behavior. At a join another edge could supply a different value.
pub(crate) fn emit_branch(
    out: &mut String,
    view: &ModuleView<'_>,
    fa: &FuncAnalysis,
    index: usize,
    leaf: bool,
) -> bool {
    let inst = &fa.insts[index];
    let (a, b, target, test) = match inst.op {
        DecodedOp::JStrictEq { a, b, target } => (a, b, target, "_eq"),
        DecodedOp::JStrictNeq { a, b, target } => (a, b, target, "!_eq"),
        _ => return false,
    };
    // Backedges have their own fuel and pause sequence.
    if index == 0 || target <= inst.pc || fa.label_pcs.contains(&inst.pc) {
        return false;
    }
    let DecodedOp::LoadStr { dst, sid } = fa.insts[index - 1].op else {
        return false;
    };
    if dst != b || a == b {
        return false;
    }
    let Some(s) = view.string_entry(sid) else {
        return false;
    };
    let len = s.raw.len();
    if s.is_two_byte || !(1..=32).contains(&len) || !s.raw.is_ascii() {
        return false;
    }

    let _ = writeln!(out, "    {{ int _eq = r{a} == r{b};");
    let _ = writeln!(
        out,
        "      if (__builtin_expect(!_eq && (r{a} & PTAG_MASK) == PTAG_STRING, 1)) {{"
    );
    let _ = writeln!(
        out,
        "        const uint8_t *_s = cage + (uint32_t)r{a}; uint32_t _m, _n, _bl;"
    );
    out.push_str("        memcpy(&_m, _s, 4); memcpy(&_n, _s + OFF_HDR_EXTRA, 4);\n");
    // Inline, external and sliced strings all carry their UTF-16 length in the header.
    // Reject a different length without touching storage or bailing from a leaf.
    let _ = writeln!(out, "        if (_n != {len}u) _eq = 0;");
    out.push_str("        else if (__builtin_expect((_m & (0xffu | FLAG_TWO_BYTE)) == CELL_STRING_INLINE, 1)) {\n");
    out.push_str("          memcpy(&_bl, _s + OFF_STR_INLINE_BYTE_LEN, 4);\n");
    let _ = write!(
        out,
        "          _eq = _bl >= {len}u && memcmp(_s + OFF_STR_INLINE_DATA, \""
    );
    // Hex escapes keep arbitrary literal bytes out of C syntax. memcmp includes embedded NULs.
    for byte in s.raw {
        let _ = write!(out, "\\x{byte:02x}");
    }
    let _ = writeln!(out, "\", {len}u) == 0;");
    if leaf {
        out.push_str("        } else { FL_BAIL(); }\n");
    } else {
        let _ = writeln!(
            out,
            "        }} else _eq = inline_str_strict_eq(vm, cage, r{a}, r{b});"
        );
    }
    let label = if leaf { "L_fl_pc" } else { "L_pc" };
    let _ = writeln!(out, "      }} if ({test}) goto {label}_{target}; }}");
    true
}

// @ref LLP 0004#literal-initialization-and-string-addition — retain the ordinary instructions at every miss.
pub(crate) fn emit_group(
    out: &mut String,
    view: &ModuleView<'_>,
    fa: &FuncAnalysis,
    index: usize,
    slots: usize,
) -> Option<usize> {
    use DecodedOp::{Add, LoadStr, NewObjectWithBuffer, PutOwnBySlot};

    let insts = &fa.insts[index..];
    match insts[0].op {
        DecodedOp::NewArray { .. } => packed_array(out, fa, index, slots),
        NewObjectWithBuffer { dst, tid } => {
            // No allocation or write may precede the last guard. Keeping the
            // destination out of the inputs also excludes self-references.
            let fields: Vec<u8> = insts[1..]
                .iter()
                .enumerate()
                .take(8)
                .map_while(|(i, inst)| match inst.op {
                    PutOwnBySlot { obj, slot, val }
                        if obj == dst
                            && val != dst
                            && usize::from(slot) == i
                            && !fa.label_pcs.contains(&inst.pc) =>
                    {
                        Some(val)
                    }
                    _ => None,
                })
                .collect();
            let count = fields.len();
            if count < 2 {
                return None;
            }
            let cap = template_capacity(view, tid)?;
            let end = insts.get(1 + count)?.pc;
            let _ = writeln!(out, "    {{ uint32_t _fields[{count}]; uint64_t _obj;");
            out.push_str("      if (");
            for (i, reg) in fields.iter().enumerate() {
                if i != 0 {
                    out.push_str(" && ");
                }
                let _ = write!(out, "pack_sv_noalloc(r{reg}, &_fields[{i}])");
            }
            let _ = writeln!(
                out,
                " && vm->obj_tmpls[{tid}u].inline_cap == {cap}u && inline_new_object_buf_prefix(vm, cage, {tid}u, _fields, {count}u, &_obj)) {{ r{dst} = _obj; goto literal_end_{end}; }} }}"
            );
            Some(index + 1 + count)
        }
        Add { dst: sum, a, b } => {
            let LoadStr { dst: text, sid } = insts.get(1)?.op else {
                return None;
            };
            let Add {
                dst,
                a: left,
                b: right,
            } = insts.get(2)?.op
            else {
                return None;
            };
            if dst != sum
                || left != sum
                || right != text
                || text == sum
                || fa.label_pcs.contains(&insts[1].pc)
                || fa.label_pcs.contains(&insts[2].pc)
            {
                return None;
            }
            let end = insts.get(3)?.pc;
            let _ = writeln!(
                out,
                "    {{ uint32_t _lit = vm->mod_strings[{sid}u]; uint64_t _sum;"
            );
            let _ = writeln!(
                out,
                "      if (aot_concat_three_inline(vm, cage, r{a}, r{b}, _lit, &_sum)) {{ r{sum} = _sum; r{text} = PTAG_STRING | _lit; goto literal_end_{end}; }} }}"
            );
            Some(index + 3)
        }
        _ => None,
    }
}

pub(crate) fn emit_at(
    out: &mut String,
    helpers: &mut String,
    ctx: &crate::emit::EmitCtx<'_>,
    module: Option<&crate::PreparedModule<'_>>,
    index: usize,
    resumes: &mut std::collections::BTreeSet<usize>,
) -> Option<usize> {
    match (ctx.fa.insts[index].op, module) {
        (DecodedOp::LoadUndef(_), _) => pop::emit(out, ctx, index),
        (DecodedOp::Call { .. }, Some(m)) => builder::emit(out, ctx, m, index)
            .or_else(|| crate::empty_pair::emit(out, helpers, ctx, m, index)),
        (DecodedOp::CallThis1 { .. }, Some(m)) => {
            search::emit(out, helpers, ctx, m, index);
            None
        }
        (DecodedOp::Call1 { .. }, Some(m)) => crate::single_map::emit(out, helpers, ctx, m, index),
        // @ref LLP 0037.000#74 — try the single-source bulk copy before
        // building a record one field at a time. Mixed inputs can recover
        // at the first observable getter using the general record plan.
        (DecodedOp::NewObjectWithBuffer { .. }, _)
            if matches!(ctx.fa.insts.get(index + 1)?.op, DecodedOp::GetById { .. }) =>
        {
            copy_prefix(out, ctx.view, ctx.fa, index, ctx.cse.num_slots)
                .or_else(|| record::emit(out, ctx, index, resumes))
        }
        _ => record::emit(out, ctx, index, resumes).or_else(|| emit_group(out, ctx.view, ctx.fa, index, ctx.cse.num_slots)),
    }
}

// @ref LLP 0004#literal-initialization-and-string-addition — a fresh object may
// copy slots after one matching template guard or individual own-cache hits.
fn copy_prefix(
    out: &mut String,
    view: &ModuleView<'_>,
    fa: &FuncAnalysis,
    index: usize,
    slots: usize,
) -> Option<usize> {
    use DecodedOp::*;
    let code = &fa.insts[index..];
    let NewObjectWithBuffer { dst, tid } = code[0].op else {
        return None;
    };
    let GetById { obj: src, .. } = code[1].op else {
        return None;
    };
    if src == dst {
        return None;
    }
    let mut sites = Vec::new();
    // Read results may survive the copy or be saved by common subexpression
    // elimination. Only the last definition of each register reaches the exit.
    let mut results = std::collections::BTreeMap::new();
    let mut pos = 1;
    while sites.len() < 16 {
        let Some(read) = code.get(pos) else { break };
        let GetById {
            obj,
            dst: tmp,
            ic,
            atom,
        } = read.op
        else {
            break;
        };
        if obj != src || tmp == dst || tmp == src || fa.label_pcs.contains(&read.pc) {
            break;
        }
        let mut store = pos + 1;
        let saved = match code.get(store)?.op {
            Mov { dst: save, src: r }
                if r == tmp
                    && save != src
                    && save != dst
                    && !fa.label_pcs.contains(&code[store].pc) =>
            {
                store += 1;
                Some(save)
            }
            _ => None,
        };
        let PutOwnBySlot {
            obj: target,
            slot,
            val,
        } = code.get(store)?.op
        else {
            break;
        };
        if dst != target
            || val != tmp
            || slot as usize != sites.len()
            || fa.label_pcs.contains(&code[store].pc)
        {
            break;
        }
        results.insert(tmp, sites.len());
        if let Some(reg) = saved {
            results.insert(reg, sites.len());
        }
        sites.push((ic, u32::from(atom)));
        pos = store + 1;
    }
    let count = sites.len();
    let next = index + pos;
    if count < 3 {
        return None;
    }
    let live = fa.live_in.get(next)?;
    let end = fa.insts[next].pc;
    let cap = template_capacity(view, tid)?;
    writeln!(
        out,
        "    do {{ /* packed literal copy */
        if ((r{src} & PTAG_MASK) != PTAG_OBJECT) break;
        const uint8_t *_src = cage + (uint32_t)r{src};
        uint64_t _h, _k, _new; memcpy(&_h, _src, 8);
        if ((uint8_t)_h != CELL_OBJECT || !(_h >> 32) || (uint16_t)(_h >> 16) < {count}u) break;"
    )
    .ok()?;
    let same_layout = layout(view, tid).is_some_and(|keys| {
        keys.len() >= count && sites.iter().zip(keys).all(|(&(_, atom), key)| atom == key)
    });
    if same_layout {
        writeln!(
            out,
            "        const ObjTmplEntry *_layout = &vm->obj_tmpls[{tid}u];
        if (!_layout->ready || (uint32_t)(_h >> 32) != _layout->shape_id) {{"
        )
        .ok()?;
    }
    for (i, (ic, _)) in sites.iter().enumerate() {
        writeln!(out,"        memcpy(&_k, &ics[{ic}], 8); if (_k != PIC_OWN_KEY(_h) || ics[{ic}].entries[0].slot != {i}u) break;").ok()?;
    }
    if same_layout {
        out.push_str("        }\n");
    }
    writeln!(
        out,
        "        uint32_t _fields[{count}]; memcpy(_fields, _src + OFF_OBJ_SLOTS, sizeof(_fields));
        int _ok = 1;
        for (unsigned i=0; i<{count}u; ++i) _ok &= (_fields[i] & STAG_MASK) != STAG_BOXED_DOUBLE;
        if (!_ok || vm->obj_tmpls[{tid}u].inline_cap != {cap}u || !inline_new_object_buf_prefix(vm,cage,{tid}u,_fields,{count}u,&_new)) break;
        r{dst} = _new;"
    )
    .ok()?;
    for (reg, slot) in results {
        if live.contains(reg) {
            writeln!(out, "        r{reg} = unpack_sv(cage, _fields[{slot}]);").ok()?;
        }
    }
    for i in 0..slots {
        writeln!(out, "        _cse_hdr_{i} = 0u;").ok()?;
    }
    writeln!(
        out,
        "        goto literal_end_{end};
    }} while (0);"
    )
    .ok()?;
    Some(next)
}

// @ref LLP 0004#literal-initialization-and-string-addition — construct the
// same packed array as a first non-numeric push, without discarded doubles.
fn packed_array(out: &mut String, fa: &FuncAnalysis, index: usize, slots: usize) -> Option<usize> {
    use DecodedOp::*;
    let code = &fa.insts[index..];
    let NewArray { dst, cap: 2..=4 } = code[0].op else {
        return None;
    };
    let GetById {
        obj, dst: tmp, ic, ..
    } = code.get(1)?.op
    else {
        return None;
    };
    if obj == dst || tmp == dst || tmp == obj {
        return None;
    }
    let mut fields = Vec::new();
    for inst in code.iter().skip(2).take(4) {
        let ArrayPush { arr, val } = inst.op else {
            break;
        };
        if arr != dst || val == dst {
            break;
        }
        fields.push(val);
    }
    let count = fields.len();
    let next = 2 + count;
    if count < 2 || fields[0] != tmp || code[1..next].iter().any(|i| fa.label_pcs.contains(&i.pc)) {
        return None;
    }
    let end = code.get(next)?.pc;
    writeln!(
        out,
        "    do {{ /* packed array literal */
        uint32_t fields[4] = {{SV_EMPTY, SV_EMPTY, SV_EMPTY, SV_EMPTY}};
        uint64_t first, array;
        if ((r{obj} & PTAG_MASK) != PTAG_OBJECT || cage[(uint32_t)r{obj}] != CELL_OBJECT ||
            !inline_pic_get_own_props(cage, (uint32_t)r{obj}, &ics[{ic}], &first) ||
            first < FIRST_TAG_BITS) break;"
    )
    .ok()?;
    for (i, &val) in fields.iter().enumerate() {
        let arg = if val == tmp {
            "first".to_string()
        } else {
            format!("r{val}")
        };
        writeln!(
            out,
            "        if (!pack_sv_noalloc({arg}, &fields[{i}])) break;"
        )
        .ok()?;
    }
    // Both cells are fresh nursery allocations. All fallible work precedes publication.
    writeln!(
        out,
        "        if (!aot_new_tagged_array(vm, cage, &array)) break;
        uint32_t len = {count}u, store = rd_u32(cage + (uint32_t)array + 12);
        memcpy(cage + store + OFF_SVA_SLOTS, fields, sizeof fields);
        memcpy(cage + store + OFF_SVA_LEN, &len, 4);
        memcpy(cage + (uint32_t)array + 4, &len, 4);
        r{dst} = array;
        r{tmp} = first;"
    )
    .ok()?;
    for i in 0..slots {
        writeln!(out, "        _cse_hdr_{i} = 0u;").ok()?;
    }
    writeln!(out, "        goto literal_end_{end};\n    }} while (0);").ok()?;
    Some(index + next)
}
