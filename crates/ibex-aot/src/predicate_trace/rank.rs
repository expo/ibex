//! @ref LLP 0037.000#112 — validate each intervening method before skipping the frames.
//! Prove a private method and a descending search from the getter through the return.
use super::*;
use crate::literal::search::{Search, plan};

pub(super) struct Rank {
    get: u32,
    select: u32,
    find: u32,
    atom: u16,
    ic: u8,
    brand: u8,
    pub(super) n: i8,
    pub(super) search: Search,
}

pub(super) fn choose(m: &PreparedModule<'_>, predictions: Predictions<'_>) -> Option<Rank> {
    m.analyses
        .iter()
        .flatten()
        .filter(|f| f.insts.len() == 4)
        .filter_map(|f| probe(m, predictions, f))
        // Without traffic, prefer the shortest traversal. A different
        // getter must still fall back before the search spends a tick.
        .max_by_key(|(hits, rank)| {
            (
                *hits,
                hits.is_none()
                    .then(|| std::cmp::Reverse(rank.n.unsigned_abs())),
            )
        })
        .map(|(_, r)| r)
}

fn probe(
    m: &PreparedModule<'_>,
    predictions: Predictions<'_>,
    g: &FuncAnalysis,
) -> Option<(Option<u64>, Rank)> {
    if g.meta.num_params != 0 || !ordinary(g) || !m.compiled_fns.contains(&g.fn_id) {
        return None;
    }
    let LoadThis(path) = g.insts[0].op else {
        return None;
    };
    let LoadI8 { dst: rank, imm: n } = g.insts[1].op else {
        return None;
    };
    let call = &g.insts[2];
    let CallProp1 {
        dst,
        obj,
        a0,
        atom,
        ic,
    } = call.op
    else {
        return None;
    };
    if obj != path || rank == path || a0 != rank || g.insts[3].op != Ret(dst) {
        return None;
    }
    let select = predictions.single(g, call)?;
    let hits = match predictions {
        Predictions::Observed(p) => Some(
            p.mono_calls
                .get(&(g.fn_id, (call.pc + call.len - 1) as u32))?
                .1,
        ),
        Predictions::Static(_) => None,
    };
    let f = m.analyses.get(select as usize)?.as_ref()?;
    if f.meta.num_params != 1
        || !ordinary(f)
        || f.insts.len() != 16
        || !m.compiled_fns.contains(&select)
    {
        return None;
    }
    let op = |i: usize| f.insts[i].op;
    let pc = |i: usize| f.insts[i].pc;
    let LoadThis(recv) = op(0) else { return None };
    let GetUpvals {
        dst: cap,
        start: brand,
        count: 2,
    } = op(1)
    else {
        return None;
    };
    let LoadUndef(blank) = op(2) else { return None };
    let LoadCell { dst: base, cell } = op(5) else {
        return None;
    };
    let LoadCell {
        dst: callee,
        cell: other,
    } = op(8)
    else {
        return None;
    };
    let CallThis1 {
        dst: index,
        callee: method,
        this_r,
        a0: 0,
    } = op(9)
    else {
        return None;
    };
    let LoadNull(result) = op(11) else {
        return None;
    };
    let GetById {
        obj: holder,
        dst: list,
        atom: field,
        ..
    } = op(13)
    else {
        return None;
    };
    let live = |r, i, j| {
        (i..j).all(|k| {
            !crate::analyze::op_use_def(op(k), f.meta.num_regs)
                .1
                .contains(r)
        })
    };
    if recv == 0
        || cell != cap
        || cap.checked_add(1)? != other
        || !live(0, 1, 4)
        || !live(0, 5, 9)
        || !live(recv, 1, 10)
        || !live(cap, 2, 5)
        || !live(other, 2, 8)
        || !matches!(op(3),JStrictNeq{a:0,b,target} if b==blank&&target==pc(5))
        || op(4) != LoadZero(0)
        || op(6) != LoadThis(base.checked_add(1)?)
        || !matches!(op(7),CallBuiltin{bid:402,argc:2,base:b,..}if b==base)
        || this_r != recv
        || callee != method
        || holder != recv
        || list == index
        || !matches!(op(10),JStrictNeqI8{a,imm:-1,target}if a==index&&target==pc(13))
        || !matches!(op(12),Jmp{target}if target==pc(15))
        || !matches!(op(14),GetByVal{dst,obj,key}if obj==list&&key==index&&dst==result)
        || op(15) != Ret(result)
    {
        return None;
    }
    let find = predictions.single(f, &f.insts[9])?;
    if !m.compiled_fns.contains(&find) {
        return None;
    }
    let search = plan(m.analyses.get(find as usize)?.as_ref()?)?;
    if search.field != field {
        return None;
    }
    Some((
        hits,
        Rank {
            get: g.fn_id,
            select,
            find,
            atom,
            ic,
            n,
            brand,
            search,
        },
    ))
}

impl Rank {
    pub(super) fn emit(&self, p: &str, id: u32) -> String {
        let Self {
            get,
            select,
            find,
            atom,
            ic,
            n,
            brand,
            search,
        } = self;
        let Search {
            array,
            global,
            predicate,
            stride,
            ..
        } = search;
        // ibex_aot_search does not touch the live fuel on failure. Undo
        // its successful publication until the entire trace commits.
        let child = *brand + 1;
        format!(
            r#"
static inline int rank_{id}(VmState *vm, CallFrame *fp, uint64_t recv, uint32_t *left,uint64_t *out){{
 uint8_t *cage=vm->cage_base;
 uint64_t method,brand,target,unused;
 TR(*left>3 && tr_cl(vm,*out,{get},{p}_fn_{get}));
 TR(aot_get_callee(vm,cage,recv,{atom},&vm->funcs[{get}].ics[{ic}],&method));
 TR(tr_cl(vm,method,{select},{p}_fn_{select}));
 TR(tr_cell(cage,tr_up(cage,method,{brand}),&brand));
 TR(ibex_try_private_brand_get(vm,cage,brand,recv,&unused));
 TR(tr_cell(cage,tr_up(cage,method,{child}),&target));
 uint32_t save=vm->fuel_budget_left;
 TR(ibex_aot_search(vm,fp,recv,target,f64_to_u64((double){n}),{find},{p}_fn_{find},{array},{global},{predicate},{stride},*left-2u,out));
 *left=vm->fuel_budget_left;
 vm->fuel_budget_left=save;
 return 1;
}}
"#
        )
    }
}
