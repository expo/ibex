//! @ref LLP 0037.000#226 — guard a loop-invariant callback once per fuel slice.
//! Nothing in the specialized region can allocate, throw or call out.
use super::{Context, FuncAnalysis, Inst, RegSet, emit_unboxed_body, numeric, op_use_def};
use crate::analyze::DecodedOp::*;
use std::fmt::Write;

struct Fold {
    array: u8,
    callback: u8,
    index: u8,
    acc: u8,
    op: char,
}

fn fold(fa: &FuncAnalysis, top: usize) -> Option<Fold> {
    let t = fa.insts.get(top..top + 8)?;
    let GetLength {
        dst: len,
        obj: array,
    } = t[0].op
    else {
        return None;
    };
    let (JLess {
        a: index,
        b,
        target,
    }
    | JLessN {
        a: index,
        b,
        target,
    }) = t[1].op
    else {
        return None;
    };
    if b != len || target != t[3].pc || !matches!(t[2].op, Jmp { target } if target == t[7].pc) {
        return None;
    }
    let Call2 {
        dst: value,
        callee: callback,
        a0,
        a1,
    } = t[3].op
    else {
        return None;
    };
    if (a0, a1) != (array, index) {
        return None;
    }
    let (acc, left, right, op) = match t[4].op {
        Add { dst, a, b } | AddN { dst, a, b } => (dst, a, b, '+'),
        Sub { dst, a, b } | SubN { dst, a, b } => (dst, a, b, '-'),
        Mul { dst, a, b } | MulN { dst, a, b } => (dst, a, b, '*'),
        Div { dst, a, b } | DivN { dst, a, b } => (dst, a, b, '/'),
        _ => return None,
    };
    if (left, right) != (acc, value)
        || !matches!(t[5].op, AddI8N { dst, src, imm: 1 } | IncDec { dst, old: src, delta: 1 }
            if dst == index && src == index)
        || !matches!(t[6].op, Jmp { target } if target == t[0].pc)
    {
        return None;
    }
    // The length and call result may reuse a register. Neither can
    // clobber a carried input or escape the chunk at the next header.
    let mut carried = RegSet::EMPTY;
    for r in [array, callback, index, acc] {
        carried.insert(r);
    }
    if carried.len() != 4
        || [len, value]
            .iter()
            .any(|&r| carried.contains(r) || fa.live_in[top].contains(r))
    {
        return None;
    }
    Some(Fold {
        array,
        callback,
        index,
        acc,
        op,
    })
}

struct Leaf<'a> {
    fa: &'a FuncAnalysis,
    read: u8,
    math: &'a [Inst],
    result: u8,
    locals: RegSet,
}

fn leaf(fa: &FuncAnalysis) -> Option<Leaf<'_>> {
    if fa.meta.flags & !(ibex_bc::FUNC_FLAG_NON_CONSTRUCTOR | ibex_bc::FUNC_FLAG_NO_PROTOTYPE) != 0
        || fa.meta.num_params != 2
        || fa.meta.num_upvalues != 0
        || fa.meta.num_regs > 16
        || !fa.handlers.is_empty()
        || !(2..=10).contains(&fa.insts.len())
    {
        return None;
    }
    let (first, rest) = fa.insts.split_first()?;
    let (last, math) = rest.split_last()?;
    let GetByVal {
        dst: read,
        obj: 0,
        key: 1,
    } = first.op
    else {
        return None;
    };
    let Ret(result) = last.op else { return None };
    // Only the induction variable and the read begin as numbers.
    // In particular, do not treat the array or 'this' as a number.
    let mut locals = RegSet::EMPTY;
    locals.insert(1);
    locals.insert(read);
    for inst in math {
        let dst = numeric(inst)?;
        let (uses, _) = op_use_def(inst.op, fa.meta.num_regs);
        if !uses.difference(locals).is_empty() {
            return None;
        }
        locals.insert(dst);
    }
    locals.contains(result).then_some(Leaf {
        fa,
        read,
        math,
        result,
        locals,
    })
}

pub(super) fn emit(ctx: &Context<'_>, top: usize) -> Option<String> {
    let Fold {
        array,
        callback,
        index,
        acc,
        op,
    } = fold(ctx.fa, top)?;
    if !crate::paths::enabled() {
        return None;
    }
    // Cap expansion independently of the number of closures created at
    // runtime. Extra targets always have the scalar dispatch path.
    let targets: Vec<_> = ctx
        .module
        .analyses
        .iter()
        .flatten()
        .filter(|f| ctx.module.compiled_fns.contains(&f.fn_id))
        .filter_map(leaf)
        .take(8)
        .collect();
    if targets.is_empty() {
        return None;
    }
    let min = 4 + 2 * targets.len();
    let p = ctx.prefix;
    let mut out = String::new();
    let _ = writeln!(
        out,
        r#"    do {{ /* ordered callback fold */
        if (budget <= {ticks}u || vm->gc_stress || vm->aot_depth >= IBEX_AOT_MAX_DEPTH ||
            fp + 1 >= vm->frames_end || (r{callback} & PTAG_MASK) != PTAG_OBJECT ||
            r{acc} >= FIRST_TAG_BITS || r{index} >= UINT64_C(0x41f0000000000000)) break;
        const uint8_t *_cl = cage + (uint32_t)r{callback};
        if (*_cl != CELL_CLOSURE || rd_u32(_cl + OFF_CL_MOD_ID) != vm->cur_module_id) break;
        uint32_t _target = rd_u32(_cl + OFF_HDR_EXTRA);
        double _iv = u64_to_f64(r{index});
        uint32_t _i = (uint32_t)_iv, _len;
        uint8_t *_bytes; uint16_t _kind;
        if ((double)_i != _iv ||
            !{p}_ta_hoist_resolve(vm, cage, r{array}, 0, &_bytes, &_len, &_kind) || _kind != 8u ||
            rd_u32(cage + (uint32_t)r{array} + 32u) || _len != rd_u32(cage + (uint32_t)r{array} + 4u) ||
            _i >= _len || _len - _i < {min}u) break;
        uint32_t _n = (budget - 1u) / 2u;
        if (_n > _len - _i) _n = _len - _i;
        uint32_t _end = _i + _n;
        double _acc = u64_to_f64(r{acc});
        switch (_target) {{"#,
        ticks = 2 * min
    );
    for Leaf {
        fa,
        read,
        math,
        result,
        locals,
    } in targets
    {
        let id = fa.fn_id;
        let regs = fa.meta.num_regs;
        let _ = writeln!(
            out,
            r#"        case {id}u:
            if (!vm->funcs[{id}].code || vm->funcs[{id}].aot_fn != {p}_fn_{id} ||
                (size_t)(vm->reg_stack_end - (fp->regs + fp->num_regs)) < {regs}u) break;
            for (; _i < _end; ++_i) {{"#
        );
        for r in locals.iter() {
            let _ = writeln!(out, "                double _d{r};");
        }
        let _ = writeln!(
            out,
            "                _d1 = (double)_i;\n                memcpy(&_d{read}, _bytes + (size_t)_i * 8u, 8u);"
        );
        emit_unboxed_body(&mut out, ctx.view, math, None, "                ");
        // @ref LLP 0004#ordered-typed-reductions — preserve the dependency on every previous result.
        let _ = writeln!(
            out,
            "                _acc {op}= _d{result};\n            }}\n            break;"
        );
    }
    let _ = writeln!(
        out,
        r#"        }}
        if (_i == _end) {{
            r{index} = f64_to_u64((double)_i);
            r{acc} = f64_to_u64(_acc);
            budget -= 2u * _n;
        }}
    }} while (0);"#
    );
    Some(out)
}
