//! Call-graph topological ordering, indirect-call tainting, and boundary-checked callee closure
//! (split from `verify_summary.rs`).

use std::collections::BTreeSet;

use crate::ir::*;
use crate::verify_summary::FnSummary;

/// Compute a bottom-up topological order (callees before callers) over `module.functions`.
/// Cyclic/recursive functions are appended deterministically so summaries remain sound.
pub(crate) fn topo_order_functions(module: &Module) -> Vec<usize> {
    let nf = module.functions.len();
    let mut deps: Vec<BTreeSet<usize>> = vec![BTreeSet::new(); nf];
    for (i, f) in module.functions.iter().enumerate() {
        collect_direct_callees_stmts(&f.body, &mut deps[i]);
        deps[i].remove(&i);
    }
    let mut visited = vec![0u8; nf]; // 0 = unvisited, 1 = visiting, 2 = done
    let mut order = Vec::with_capacity(nf);
    fn dfs(u: usize, deps: &[BTreeSet<usize>], visited: &mut [u8], order: &mut Vec<usize>) {
        visited[u] = 1;
        for &v in &deps[u] {
            if visited[v] == 0 {
                dfs(v, deps, visited, order);
            }
        }
        visited[u] = 2;
        order.push(u);
    }
    for i in 0..nf {
        if visited[i] == 0 {
            dfs(i, &deps, &mut visited, &mut order);
        }
    }
    order
}

pub(crate) fn collect_direct_callees_stmts(stmts: &[Stmt], out: &mut BTreeSet<usize>) {
    for s in stmts {
        match s {
            Stmt::Let { init, .. }
            | Stmt::Assign { value: init, .. }
            | Stmt::ExprStmt { expr: init, .. } => collect_direct_callees_expr(init, out),
            Stmt::IndexAssign {
                buf, index, value, ..
            } => {
                collect_direct_callees_expr(buf, out);
                collect_direct_callees_expr(index, out);
                collect_direct_callees_expr(value, out);
            }
            Stmt::BinaryWrite { buf, offset, value, .. }
            | Stmt::SimdStore { buf, index: offset, value, .. }
            | Stmt::Sha256CompressBlock { state: buf, src: value, offset, .. } => {
                collect_direct_callees_expr(buf, out);
                collect_direct_callees_expr(offset, out);
                collect_direct_callees_expr(value, out);
            }
            Stmt::If {
                cond,
                then_body,
                else_body,
                ..
            } => {
                collect_direct_callees_expr(cond, out);
                collect_direct_callees_stmts(then_body, out);
                collect_direct_callees_stmts(else_body, out);
            }
            Stmt::While { cond, body, .. } => {
                collect_direct_callees_expr(cond, out);
                collect_direct_callees_stmts(body, out);
            }
            Stmt::ForCounted(cf) => {
                collect_direct_callees_expr(&cf.init, out);
                collect_direct_callees_expr(&cf.limit, out);
                collect_direct_callees_stmts(&cf.body, out);
            }
            Stmt::SwitchUnion {
                arms, default_body, ..
            } => {
                for a in arms {
                    collect_direct_callees_stmts(&a.body, out);
                }
                collect_direct_callees_stmts(default_body, out);
            }
            Stmt::SwitchInt {
                scrutinee,
                arms,
                default_body,
                ..
            } => {
                collect_direct_callees_expr(scrutinee, out);
                for (_, b) in arms {
                    collect_direct_callees_stmts(b, out);
                }
                collect_direct_callees_stmts(default_body, out);
            }
            Stmt::Return { value: Some(v), .. } | Stmt::Fail { code: v, .. } => {
                collect_direct_callees_expr(v, out)
            }
            Stmt::Print { args, .. } => {
                for a in args {
                    collect_direct_callees_expr(a, out);
                }
            }
            Stmt::Contract { cond, .. } => collect_direct_callees_expr(cond, out),
            Stmt::Return { value: None, .. }
            | Stmt::Break { .. }
            | Stmt::Continue { .. } => {}
        }
    }
}

pub(crate) fn collect_direct_callees_expr(e: &Expr, out: &mut BTreeSet<usize>) {
    match &e.kind {
        ExprKind::Call { callee, args } => {
            out.insert(callee.0 as usize);
            for a in args {
                collect_direct_callees_expr(a, out);
            }
        }
        ExprKind::FnRef(callee) => {
            out.insert(callee.0 as usize);
        }
        ExprKind::Closure { fn_id, captures } => {
            out.insert(fn_id.0 as usize);
            for c in captures {
                collect_direct_callees_expr(c, out);
            }
        }
        ExprKind::ComptimeTable { fill_fn, .. } => {
            out.insert(fill_fn.0 as usize);
        }
        ExprKind::Bin { left, right, .. }
        | ExprKind::I53Bin { left, right, .. }
        | ExprKind::IntDiv { left, right, .. }
        | ExprKind::Wrap64Bin { left, right, .. }
        | ExprKind::IndexGet {
            buf: left,
            index: right,
            ..
        }
        | ExprKind::SlabAtField {
            slab: left,
            index: right,
            ..
        }
        | ExprKind::SlabRowRev {
            slab: left,
            index: right,
            ..
        }
        | ExprKind::BinaryRead {
            buf: left,
            offset: right,
            ..
        }
        | ExprKind::SimdLoad {
            buf: left,
            index: right,
            ..
        }
        | ExprKind::ValueArrayPush {
            arr: left,
            value: right,
        } => {
            collect_direct_callees_expr(left, out);
            collect_direct_callees_expr(right, out);
        }
        ExprKind::Un { arg, .. }
        | ExprKind::Bit64Un { arg, .. }
        | ExprKind::Cast { arg, .. }
        | ExprKind::FieldGet { base: arg, .. }
        | ExprKind::UnionTag { base: arg, .. }
        | ExprKind::UnionFieldGet { base: arg, .. }
        | ExprKind::LengthGet { buf: arg }
        | ExprKind::OpenSlab { bytes: arg, .. }
        | ExprKind::NewTypedArray { len: arg, .. }
        | ExprKind::FixedArrayRepeat { fill: arg, .. }
        | ExprKind::FixedArrayInit { body: arg, .. }
        | ExprKind::NewValueArray {
            initial_cap: arg, ..
        }
        | ExprKind::ValueArrayPop { arr: arg }
        | ExprKind::ValueArrayClear { arr: arg }
        | ExprKind::Old(arg)
        | ExprKind::RangedCheck { expr: arg, .. } => collect_direct_callees_expr(arg, out),
        ExprKind::Ternary {
            cond,
            then_expr,
            else_expr,
        }
        | ExprKind::BufFormatWrite {
            buf: cond,
            offset: then_expr,
            value: else_expr,
            ..
        }
        | ExprKind::ParseF64 {
            buf: cond,
            start: then_expr,
            end: else_expr,
            ..
        }
        | ExprKind::FixedArrayWith {
            base: cond,
            index: then_expr,
            value: else_expr,
            ..
        }
        | ExprKind::Quantifier {
            lo: cond,
            hi: then_expr,
            body: else_expr,
            ..
        } => {
            collect_direct_callees_expr(cond, out);
            collect_direct_callees_expr(then_expr, out);
            collect_direct_callees_expr(else_expr, out);
        }
        ExprKind::StrSlice { base, start, end, .. }
        | ExprKind::Subarray {
            base, start, end, ..
        }
        | ExprKind::Clamp {
            val: base,
            lo: start,
            hi: end,
            ..
        } => {
            collect_direct_callees_expr(base, out);
            collect_direct_callees_expr(start, out);
            collect_direct_callees_expr(end, out);
        }
        ExprKind::Math { args, .. }
        | ExprKind::FloatBits { args, .. }
        | ExprKind::StrOp { args, .. }
        | ExprKind::SimdOp { args, .. }
        | ExprKind::StructLit { fields: args, .. }
        | ExprKind::UnionLit { fields: args, .. }
        | ExprKind::FixedArrayLit { elems: args, .. }
        | ExprKind::CallParam { args, .. } => {
            for a in args {
                collect_direct_callees_expr(a, out);
            }
        }
        ExprKind::LitF64(_)
        | ExprKind::LitI32(_)
        | ExprKind::LitU32(_)
        | ExprKind::LitI53(_)
        | ExprKind::LitI64(_)
        | ExprKind::LitU64(_)
        | ExprKind::LitBool(_)
        | ExprKind::Local(_)
        | ExprKind::Global(_)
        | ExprKind::BytesLit(_)
        | ExprKind::ConstTable(_)
        | ExprKind::ResultVal => {}
    }
}

/// Taint every callee called inside any `Stmt::Contract` expression (which executes before
/// preconditions hold under `ContractMode::Boundary`) or via `FnRef`/`Closure`/`ComptimeTable`.
fn taint_contract_and_indirect_callees_stmts(stmts: &[Stmt], summaries: &mut [FnSummary]) {
    for s in stmts {
        match s {
            Stmt::Contract { cond, .. } => {
                crate::verify_v010::taint_callees_in_expr(cond, summaries);
            }
            Stmt::If { then_body, else_body, .. } => {
                taint_contract_and_indirect_callees_stmts(then_body, summaries);
                taint_contract_and_indirect_callees_stmts(else_body, summaries);
            }
            Stmt::While { body, .. } => {
                taint_contract_and_indirect_callees_stmts(body, summaries);
            }
            Stmt::ForCounted(cf) => {
                taint_contract_and_indirect_callees_stmts(&cf.body, summaries);
            }
            Stmt::SwitchUnion { arms, default_body, .. } => {
                for a in arms {
                    taint_contract_and_indirect_callees_stmts(&a.body, summaries);
                }
                taint_contract_and_indirect_callees_stmts(default_body, summaries);
            }
            Stmt::SwitchInt { arms, default_body, .. } => {
                for (_, b) in arms {
                    taint_contract_and_indirect_callees_stmts(b, summaries);
                }
                taint_contract_and_indirect_callees_stmts(default_body, summaries);
            }
            Stmt::Let { .. }
            | Stmt::Assign { .. }
            | Stmt::IndexAssign { .. }
            | Stmt::BinaryWrite { .. }
            | Stmt::SimdStore { .. }
            | Stmt::Sha256CompressBlock { .. }
            | Stmt::Return { .. }
            | Stmt::Break { .. }
            | Stmt::Continue { .. }
            | Stmt::ExprStmt { .. }
            | Stmt::Print { .. }
            | Stmt::Fail { .. } => {}
        }
    }
}

fn taint_fn_refs_expr(e: &Expr, summaries: &mut [FnSummary]) {
    match &e.kind {
        ExprKind::FnRef(id) => {
            if let Some(s) = summaries.get_mut(id.0 as usize) {
                s.all_callers_proved_requires = false;
                s.all_callers_proved_requires_boundary = false;
            }
        }
        ExprKind::Closure { fn_id, captures } => {
            if let Some(s) = summaries.get_mut(fn_id.0 as usize) {
                s.all_callers_proved_requires = false;
                s.all_callers_proved_requires_boundary = false;
            }
            for c in captures {
                taint_fn_refs_expr(c, summaries);
            }
        }
        ExprKind::ComptimeTable { fill_fn, .. } => {
            if let Some(s) = summaries.get_mut(fill_fn.0 as usize) {
                s.all_callers_proved_requires = false;
                s.all_callers_proved_requires_boundary = false;
            }
        }
        ExprKind::Call { args, .. }
        | ExprKind::Math { args, .. }
        | ExprKind::FloatBits { args, .. }
        | ExprKind::StrOp { args, .. }
        | ExprKind::SimdOp { args, .. }
        | ExprKind::StructLit { fields: args, .. }
        | ExprKind::UnionLit { fields: args, .. }
        | ExprKind::FixedArrayLit { elems: args, .. }
        | ExprKind::CallParam { args, .. } => {
            for a in args {
                taint_fn_refs_expr(a, summaries);
            }
        }
        ExprKind::Bin { left, right, .. }
        | ExprKind::I53Bin { left, right, .. }
        | ExprKind::IntDiv { left, right, .. }
        | ExprKind::Wrap64Bin { left, right, .. }
        | ExprKind::IndexGet { buf: left, index: right, .. }
        | ExprKind::SlabAtField { slab: left, index: right, .. }
        | ExprKind::SlabRowRev { slab: left, index: right, .. }
        | ExprKind::BinaryRead { buf: left, offset: right, .. }
        | ExprKind::SimdLoad { buf: left, index: right, .. }
        | ExprKind::ValueArrayPush { arr: left, value: right } => {
            taint_fn_refs_expr(left, summaries);
            taint_fn_refs_expr(right, summaries);
        }
        ExprKind::Un { arg, .. }
        | ExprKind::Bit64Un { arg, .. }
        | ExprKind::Cast { arg, .. }
        | ExprKind::FieldGet { base: arg, .. }
        | ExprKind::UnionTag { base: arg, .. }
        | ExprKind::UnionFieldGet { base: arg, .. }
        | ExprKind::LengthGet { buf: arg }
        | ExprKind::OpenSlab { bytes: arg, .. }
        | ExprKind::NewTypedArray { len: arg, .. }
        | ExprKind::FixedArrayRepeat { fill: arg, .. }
        | ExprKind::FixedArrayInit { body: arg, .. }
        | ExprKind::NewValueArray { initial_cap: arg, .. }
        | ExprKind::ValueArrayPop { arr: arg }
        | ExprKind::ValueArrayClear { arr: arg }
        | ExprKind::Old(arg)
        | ExprKind::RangedCheck { expr: arg, .. } => taint_fn_refs_expr(arg, summaries),
        ExprKind::Ternary { cond: a, then_expr: b, else_expr: c }
        | ExprKind::BufFormatWrite { buf: a, offset: b, value: c, .. }
        | ExprKind::ParseF64 { buf: a, start: b, end: c, .. }
        | ExprKind::FixedArrayWith { base: a, index: b, value: c, .. }
        | ExprKind::Quantifier { lo: a, hi: b, body: c, .. }
        | ExprKind::StrSlice { base: a, start: b, end: c, .. }
        | ExprKind::Subarray { base: a, start: b, end: c, .. }
        | ExprKind::Clamp { val: a, lo: b, hi: c, .. } => {
            taint_fn_refs_expr(a, summaries);
            taint_fn_refs_expr(b, summaries);
            taint_fn_refs_expr(c, summaries);
        }
        ExprKind::LitF64(_)
        | ExprKind::LitI32(_)
        | ExprKind::LitU32(_)
        | ExprKind::LitI53(_)
        | ExprKind::LitI64(_)
        | ExprKind::LitU64(_)
        | ExprKind::LitBool(_)
        | ExprKind::Local(_)
        | ExprKind::Global(_)
        | ExprKind::BytesLit(_)
        | ExprKind::ConstTable(_)
        | ExprKind::ResultVal => {}
    }
}

fn taint_fn_refs_stmts(stmts: &[Stmt], summaries: &mut [FnSummary]) {
    for s in stmts {
        match s {
            Stmt::Let { init, .. }
            | Stmt::Assign { value: init, .. }
            | Stmt::ExprStmt { expr: init, .. }
            | Stmt::Contract { cond: init, .. }
            | Stmt::Fail { code: init, .. } => taint_fn_refs_expr(init, summaries),
            Stmt::Return { value: Some(v), .. } => taint_fn_refs_expr(v, summaries),
            Stmt::IndexAssign { buf, index, value, .. }
            | Stmt::BinaryWrite { buf, offset: index, value, .. }
            | Stmt::SimdStore { buf, index, value, .. }
            | Stmt::Sha256CompressBlock { state: buf, src: index, offset: value, .. } => {
                taint_fn_refs_expr(buf, summaries);
                taint_fn_refs_expr(index, summaries);
                taint_fn_refs_expr(value, summaries);
            }
            Stmt::If { cond, then_body, else_body, .. } => {
                taint_fn_refs_expr(cond, summaries);
                taint_fn_refs_stmts(then_body, summaries);
                taint_fn_refs_stmts(else_body, summaries);
            }
            Stmt::While { cond, body, .. } => {
                taint_fn_refs_expr(cond, summaries);
                taint_fn_refs_stmts(body, summaries);
            }
            Stmt::ForCounted(cf) => {
                taint_fn_refs_expr(&cf.init, summaries);
                taint_fn_refs_expr(&cf.limit, summaries);
                taint_fn_refs_stmts(&cf.body, summaries);
            }
            Stmt::SwitchUnion { arms, default_body, .. } => {
                for a in arms {
                    taint_fn_refs_stmts(&a.body, summaries);
                }
                taint_fn_refs_stmts(default_body, summaries);
            }
            Stmt::SwitchInt { scrutinee, arms, default_body, .. } => {
                taint_fn_refs_expr(scrutinee, summaries);
                for (_, b) in arms {
                    taint_fn_refs_stmts(b, summaries);
                }
                taint_fn_refs_stmts(default_body, summaries);
            }
            Stmt::Print { args, .. } => {
                for a in args {
                    taint_fn_refs_expr(a, summaries);
                }
            }
            Stmt::Return { value: None, .. } | Stmt::Break { .. } | Stmt::Continue { .. } => {}
        }
    }
}

/// Compute `unchecked_ok_under_boundary` via reachability-intersected monotone removal
/// over the exhaustive call graph (`LLP 0020.025 §2`).
///
/// @ref LLP 0020.025#2-pillar-1--sound-transitive-boundary-verified-callee-elision — reachability-intersected boundary closure
pub(crate) fn compute_boundary_unchecked_closure(
    module: &mut Module,
    fn_summaries: &mut [FnSummary],
    fn_had_error: &[bool],
    vmap_overflow: &[bool],
) {
    let nf = module.functions.len();
    for g in &module.globals {
        crate::verify_v010::taint_callees_in_expr(&g.init, fn_summaries);
    }
    for f in &module.functions {
        taint_contract_and_indirect_callees_stmts(&f.body, fn_summaries);
        taint_fn_refs_stmts(&f.body, fn_summaries);
    }

    let mut callees: Vec<BTreeSet<usize>> = vec![BTreeSet::new(); nf];
    let mut callers: Vec<BTreeSet<usize>> = vec![BTreeSet::new(); nf];
    for (i, f) in module.functions.iter().enumerate() {
        collect_direct_callees_stmts(&f.body, &mut callees[i]);
        for &c in &callees[i] {
            if c < nf {
                callers[c].insert(i);
            }
        }
    }

    let is_unexported_entry_with_req = |f: &Function| -> bool {
        !f.exported
            && matches!(f.name.as_str(), "main" | "benchMain")
            && f.unchecked_depends_on_requires
    };

    let mut trusted_roots = vec![false; nf];
    let mut cand = vec![false; nf];
    for (i, f) in module.functions.iter().enumerate() {
        if fn_had_error[i] || vmap_overflow[i] || is_unexported_entry_with_req(f) {
            continue;
        }
        if f.exported || !f.unchecked_depends_on_requires {
            trusted_roots[i] = true;
        } else if fn_summaries[i].call_count > 0 && fn_summaries[i].all_callers_proved_requires_boundary {
            cand[i] = true;
        }
    }

    // Greatest fixed point via monotone removal: every caller of a surviving candidate
    // must be in `trusted_roots ∪ cand`.
    loop {
        let mut changed = false;
        for g in 0..nf {
            if !cand[g] {
                continue;
            }
            if callers[g].iter().any(|&c| !trusted_roots[c] && !cand[c]) {
                cand[g] = false;
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }

    // Intersect with forward reachability from `trusted_roots` so uncalled recursive cycles stay `false`.
    let mut reachable = trusted_roots.clone();
    let mut queue: Vec<usize> = (0..nf).filter(|&i| trusted_roots[i]).collect();
    while let Some(u) = queue.pop() {
        for &v in &callees[u] {
            if v < nf && cand[v] && !reachable[v] {
                reachable[v] = true;
                queue.push(v);
            }
        }
    }

    for i in 0..nf {
        module.functions[i].unchecked_ok_under_boundary = cand[i] && reachable[i];
    }
}
