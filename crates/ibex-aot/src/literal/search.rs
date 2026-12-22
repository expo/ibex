//! @ref LLP 0037.000#84 — keep a search result virtual until its caller consumes it.
use crate::PreparedModule;
use crate::analyze::{DecodedOp::*, FuncAnalysis, Start};
use crate::emit::EmitCtx;
use std::fmt::Write;

pub(crate) struct Search {
    pub(crate) field: u16,
    pub(crate) array: u8,
    pub(crate) global: u8,
    pub(crate) predicate: u8,
    pub(crate) stride: u8,
}

// Prove the direction, predicate and receiver from definitions. At the
// loop header only the list, the index and the remaining rank are live.
pub(crate) fn plan(f: &FuncAnalysis) -> Option<Search> {
    if f.start != Start::Entry
        || f.meta.num_params != 1
        || !f.handlers.is_empty()
        || f.meta.flags & !(ibex_bc::FUNC_FLAG_NON_CONSTRUCTOR | ibex_bc::FUNC_FLAG_NO_PROTOTYPE)
            != 0
        || f.insts.len() != 23
        || !crate::emit::loop_fast::distinct_sites(f)
    {
        return None;
    }
    let op = |k: usize| f.insts[k].op;
    let pc = |k: usize| f.insts[k].pc;
    let LoadThis(this) = op(0) else { return None };
    let GetById {
        dst: list,
        obj,
        atom: field,
        ic: array,
    } = op(2)
    else {
        return None;
    };
    let GetLength {
        dst: length,
        obj: source,
    } = op(3)
    else {
        return None;
    };
    let AddI8N {
        dst: index,
        src,
        imm: -1,
    } = op(4)
    else {
        return None;
    };
    let LoadZero(zero) = op(5) else { return None };
    if this == 0
        || !matches!(op(1),RequireObject{src} if src==this)
        || obj != this
        || list == 0
        || source != list
        || length == 0
        || length == list
        || src != length
        || index == 0
        || index == list
    {
        return None;
    }
    let scratch = |r| r != 0 && r != list && r != index;
    if !scratch(zero)
        || !matches!(op(6),JLeN{a,b,target} if a==zero && b==index && target==pc(8))
        || !matches!(op(7),Jmp{target} if target==pc(21))
    {
        return None;
    }

    let GetGlobalById {
        dst: owner,
        ic: global,
        ..
    } = op(8)
    else {
        return None;
    };
    let GetById {
        dst: method,
        obj,
        ic: predicate,
        ..
    } = op(9)
    else {
        return None;
    };
    let GetByVal {
        dst: item,
        obj: values,
        key,
    } = op(10)
    else {
        return None;
    };
    let CallThis1 {
        dst: result,
        callee,
        this_r,
        a0,
    } = op(11)
    else {
        return None;
    };
    if ![owner, method, item, result].into_iter().all(scratch)
        || owner == method
        || item == owner
        || item == method
        || obj != owner
        || values != list
        || key != index
        || callee != method
        || this_r != owner
        || a0 != item
        || !matches!(op(12),JTrue{cond,target} if cond==result && target==pc(19))
    {
        return None;
    }

    let IncDec {
        dst: dec,
        old: 0,
        delta: -1,
    } = op(13)
    else {
        return None;
    };
    let LoadZero(test) = op(15) else { return None };
    let AddI8N {
        dst: next,
        src: prev,
        imm: delta,
    } = op(19)
    else {
        return None;
    };
    let LoadI8 { dst: fail, imm: -1 } = op(21) else {
        return None;
    };
    if !scratch(dec)
        || !matches!(op(14),Mov{dst:0,src} if src==dec)
        || !scratch(test)
        || test == dec
        || !matches!(op(16),JLess{a,b,target} if (a==dec||a==0) && b==test && target==pc(18))
        || !matches!(op(17),Jmp{target} if target==pc(19))
        || !matches!(op(18),Ret(r) if r==index)
        || prev != index
        || next != index
        || delta >= 0
        || !matches!(op(20),Jmp{target} if target==pc(5))
        || !matches!(op(22),Ret(r) if r==fail)
    {
        return None;
    }
    Some(Search {
        field,
        array,
        global,
        predicate,
        stride: delta.unsigned_abs(),
    })
}

pub(super) fn emit(
    out: &mut String,
    helpers: &mut String,
    ctx: &EmitCtx<'_>,
    m: &PreparedModule<'_>,
    index: usize,
) -> Option<()> {
    let f = ctx.fa;
    if f.start != Start::Entry
        || !f.handlers.is_empty()
        || f.insts.len() - index != 7
        || !f.needs_budget
    {
        return None;
    }
    let op = |i: usize| f.insts[index + i].op;
    let pc = |i: usize| f.insts[index + i].pc;
    let CallThis1 {
        dst,
        callee,
        this_r,
        a0,
    } = op(0)
    else {
        return None;
    };
    let LoadNull(result) = op(2) else { return None };
    let GetById {
        dst: arr,
        obj,
        atom,
        ..
    } = op(4)
    else {
        return None;
    };
    if this_r == dst
        || arr == dst
        || obj != this_r
        || !matches!(op(1),JStrictNeqI8{a,imm:-1,target} if a==dst && target==pc(4))
        || !matches!(op(3),Jmp{target} if target==pc(6))
        || !matches!(op(5),GetByVal{dst:d,obj,key} if obj==arr && key==dst && d==result)
        || !matches!(op(6),Ret(r) if r==result)
    {
        return None;
    }
    let child = ctx
        .feedback?
        .mono_callee(f.fn_id, pc(0), f.insts[index].len)?;
    if !m.compiled_fns.contains(&child) {
        return None;
    }
    let Search {
        field,
        array,
        global,
        predicate,
        stride,
    } = plan(m.analyses.get(child as usize)?.as_ref()?)?;
    if field != atom {
        return None;
    }
    if !helpers.contains("#define IBEX_SEARCH") {
        helpers.push_str(include_str!("search.c"));
    }
    let prefix = ctx.prefix;
    writeln!(out,"    if (ibex_aot_search(vm,fp,r{this_r},r{callee},r{a0},{child}u,{prefix}_fn_{child},{array}u,{global}u,{predicate}u,{stride}u,budget,out_ret)) {{
        return DISPATCH_OK;
    }}").unwrap();
    Some(())
}
