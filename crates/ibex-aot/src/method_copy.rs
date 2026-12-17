//! Copy through two field accessors in an indexed method loop. A contiguous
//! prefix with one receiver shape can share prototype guards. The copy
//! changes only an existing slot, never a lookup used by those guards.
//! @ref LLP 0004#settled-decisions-post-blind-panel — exact shape, module and live method guards
use super::{Context, FuncAnalysis, guard_closure, reader};
use crate::analyze::DecodedOp::*;
use std::fmt::Write;

struct Selection {
    test_ic: u8,
    global_ic: u8,
    field_ic: u8,
    else_ic: u8,
}

struct Getter {
    id: u32,
    result_ic: u8,
    selection: Option<Selection>,
}

// Accept either this.field or a conditional projection such as
// this.mode === Mode.active ? this.left : this.right.
fn getter(ctx: &Context<'_>, id: u32) -> Option<Getter> {
    if !reader(ctx, id, 0) {
        return None;
    }
    let code = &ctx.module.analyses[id as usize].as_ref()?.insts;
    let LoadThis(this) = code.first()?.op else {
        return None;
    };
    let Ret(result) = code.last()?.op else {
        return None;
    };
    let GetById {
        dst: test,
        obj,
        ic: test_ic,
        ..
    } = code.get(1)?.op
    else {
        return None;
    };
    if obj != this {
        return None;
    }
    if code.len() == 3 && result == test {
        return Some(Getter {
            id,
            result_ic: test_ic,
            selection: None,
        });
    }
    if code.len() != 10 {
        return None;
    }
    let GetGlobalById {
        dst: g,
        ic: global_ic,
        ..
    } = code[2].op
    else {
        return None;
    };
    let GetById {
        dst: key,
        obj: constant,
        ic: field_ic,
        ..
    } = code[3].op
    else {
        return None;
    };
    let (Eq { dst, a, b } | StrictEq { dst, a, b }) = code[4].op else {
        return None;
    };
    let JFalse { cond, target } = code[5].op else {
        return None;
    };
    let GetById {
        dst: left,
        obj: l,
        ic: result_ic,
        ..
    } = code[6].op
    else {
        return None;
    };
    let Jmp { target: end } = code[7].op else {
        return None;
    };
    let GetById {
        dst: right,
        obj: r,
        ic: else_ic,
        ..
    } = code[8].op
    else {
        return None;
    };
    if [test, g, key, dst].contains(&this)
        || test == g
        || test == key
        || g != constant
        || test != a
        || key != b
        || dst != cond
        || target != code[8].pc
        || end != code[9].pc
        || l != this
        || r != this
        || result != left
        || result != right
    {
        return None;
    }
    Some(Getter {
        id,
        result_ic,
        selection: Some(Selection {
            test_ic,
            global_ic,
            field_ic,
            else_ic,
        }),
    })
}

fn method_guard(out: &mut String, ctx: &Context<'_>, site: &str, id: u32, name: &str) {
    let _ = writeln!(
        out,
        "        uint32_t _{name}_holder; {{ uint64_t _cv;
          if (!aot_loop_method(vm, cage, {site}, _shape, &_cv, &_{name}_holder)) break;"
    );
    guard_closure(out, "_cv", ctx.prefix, id);
    out.push_str("        }\n");
}

fn projection(
    ctx: &Context<'_>,
    atom: u16,
    ic: u8,
    name: &str,
    setup: &mut String,
    body: &mut String,
) -> Option<()> {
    let Getter {
        id,
        result_ic,
        selection,
    } = ctx
        .module
        .method_targets
        .get(&atom)?
        .iter()
        .take(6)
        .filter_map(|&id| getter(ctx, id))
        .max_by_key(|g| g.selection.is_some())?;
    method_guard(setup, ctx, &format!("&_sites[{ic}]"), id, name);
    writeln!(
        setup,
        "        const Pic4 *_{name} = vm->funcs[{id}u].ics;
        uint32_t _{name}_a = aot_loop_slot(&_{name}[{result_ic}], _shape);"
    )
    .ok()?;
    if let Some(Selection {
        test_ic,
        global_ic,
        field_ic,
        else_ic,
    }) = selection
    {
        writeln!(setup,"        uint32_t _{name}_b = aot_loop_slot(&_{name}[{else_ic}], _shape);
        uint32_t _{name}_test = aot_loop_slot(&_{name}[{test_ic}], _shape), _{name}_key, _{name}_owner;
        if (!aot_loop_constant(vm, cage, &_{name}[{global_ic}], &_{name}[{field_ic}], &_{name}_owner, &_{name}_key)) break;").ok()?;
        writeln!(body,"            if (_{name}_test >= _cap) break;
            uint32_t _{name}_mode; memcpy(&_{name}_mode, _obj + OFF_OBJ_SLOTS + 4u * _{name}_test, 4);
            if ((_{name}_mode & STAG_MASK) != STAG_SMI) break;
            uint32_t _{name}_slot = _{name}_mode == _{name}_key ? _{name}_a : _{name}_b;").ok()?;
    } else {
        writeln!(
            setup,
            "        uint32_t _{name}_owner = 0, _{name}_slot = _{name}_a;"
        )
        .ok()?;
    }
    Some(())
}

pub(crate) fn emit(ctx: &Context<'_>, fa: &FuncAnalysis, site: u8, cost: usize) -> Option<String> {
    let code = &fa.insts;
    if code.len() != 6 {
        return None;
    }
    let LoadThis(this) = code[0].op else {
        return None;
    };
    let CallProp0 {
        dst: to,
        obj: t,
        atom: dest,
        ic: dic,
    } = code[1].op
    else {
        return None;
    };
    let CallProp0 {
        dst: from,
        obj: f,
        atom: src,
        ic: sic,
    } = code[2].op
    else {
        return None;
    };
    let GetById {
        obj: s,
        dst: val,
        ic: load,
        ..
    } = code[3].op
    else {
        return None;
    };
    let PutById {
        obj: d,
        val: v,
        ic: store,
        ..
    } = code[4].op
    else {
        return None;
    };
    if !matches!(code[5].op, RetUndef)
        || this != t
        || this != f
        || to == this
        || to == from
        || to == val
        || to != d
        || from != s
        || val != v
    {
        return None;
    }
    let id = fa.fn_id;
    let cost = cost + 3;
    let mut setup = format!(
        "        do {{ /* copy through field accessors */
        vm->record_box_floor = 0u; /* @ref LLP 0031.020#revised-ownership-boundary — raw slots are copied below */
        if (_i >= _len) break;
        uint32_t _first, _shape;
        memcpy(&_first, cage + _st + 16 + (size_t)_i * 4u, 4);
        if ((_first & STAG_MASK) != STAG_OBJECT || cage[_first] != CELL_OBJECT) break;
        memcpy(&_shape, cage + _first + 4, 4);
        if (!_shape) break;
        const Pic4 *_sites = vm->funcs[{id}u].ics;\n"
    );
    method_guard(&mut setup, ctx, &format!("&ics[{site}]"), id, "outer");
    let mut body = String::new();
    projection(ctx, dest, dic, "to", &mut setup, &mut body)?;
    projection(ctx, src, sic, "from", &mut setup, &mut body)?;
    // No calls, shape changes or allocations inside this prefix. Exclude
    // writes to the prototype holders, global object and selector constants.
    writeln!(setup,"        const PicEntry *_load = _sites[{load}].entries, *_store = _sites[{store}].entries;
        if (!_load->shape_id || !_store->shape_id || (_load->kind_epoch & 255u) != PIC_OWN_INLINE ||
            (_store->kind_epoch & 255u) != PIC_OWN_INLINE) break;
        for (; _i < _len && budget > {cost}u; ++_i) {{
            uint32_t _sv; memcpy(&_sv, cage + _st + 16 + (size_t)_i * 4u, 4);
            if ((_sv & STAG_MASK) != STAG_OBJECT) break;
            uint8_t *_obj = cage + _sv; uint64_t _h; memcpy(&_h, _obj, 8);
            if ((uint8_t)_h != CELL_OBJECT || (uint32_t)(_h >> 32) != _shape) break;
            uint32_t _cap = (uint16_t)(_h >> 16);
{body}            if (_from_slot >= _cap || _to_slot >= _cap) break;
            uint32_t _s, _d;
            memcpy(&_s, _obj + OFF_OBJ_SLOTS + 4u * _from_slot, 4);
            memcpy(&_d, _obj + OFF_OBJ_SLOTS + 4u * _to_slot, 4);
            if (((_s | _d) & STAG_MASK) || _d == vm->global_obj || _d == _to_owner || _d == _from_owner ||
                _d == _outer_holder || _d == _to_holder || _d == _from_holder) break;
            uint64_t _sh, _dh; memcpy(&_sh, cage + _s, 8); memcpy(&_dh, cage + _d, 8);
            if ((uint8_t)_sh != CELL_OBJECT || ((uint32_t)_dh & (255u | FLAG_FROZEN)) != CELL_OBJECT ||
                (uint32_t)(_sh >> 32) != _load->shape_id || (uint32_t)(_dh >> 32) != _store->shape_id ||
                _load->slot >= (uint16_t)(_sh >> 16) || _store->slot >= (uint16_t)(_dh >> 16)) break;
            uint32_t _value; memcpy(&_value, cage + _s + OFF_OBJ_SLOTS + 4u * _load->slot, 4);
            memcpy(cage + _d + OFF_OBJ_SLOTS + 4u * _store->slot, &_value, 4);
            check_write_barrier(vm, cage, _d, _value);
            budget -= {cost}u;
        }}
        }} while (0);").ok()?;
    Some(setup)
}
