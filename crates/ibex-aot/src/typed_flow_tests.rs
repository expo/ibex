//! Exercise bytecode shapes independently of temporary allocation in the front end.
use crate::analyze::{DecodedOp, FuncAnalysis, Inst, RegSet, analyze_function};
use crate::typed_emit::{callee_only, global_def, preds};
use ibex_compile::{CompileOptions, compile_source};

fn flow(ops: &[DecodedOp]) -> FuncAnalysis {
    let code = compile_source(
        "function fixture(f,x){return f(x)}",
        &CompileOptions {
            is_script: true,
            ..Default::default()
        },
    )
    .unwrap();
    let view = ibex_bc::verify_module_header(&code).unwrap();
    let mut fa = analyze_function(&view, 1).unwrap();
    fa.insts = ops
        .iter()
        .enumerate()
        .map(|(pc, &op)| Inst { pc, len: 1, op })
        .collect();
    fa.pc_to_idx = (0..ops.len()).map(|pc| (pc, pc)).collect();
    fa.label_pcs = ops.iter().filter_map(|op| op.jump_target()).collect();
    fa.live_after = vec![RegSet::EMPTY; ops.len()];
    fa
}

#[test]
fn first_call_cannot_inherit_the_next_iterations_global() {
    use DecodedOp::*;
    let fa = flow(&[
        Call0 { dst: 2, callee: 0 },
        GetGlobalById {
            dst: 0,
            atom: 1,
            ic: 0,
        },
        JTrue { cond: 1, target: 0 },
        Ret(2),
    ]);
    let edges = preds(&fa);
    assert_eq!(global_def(&fa, &edges, 0, 0), None);
    assert_eq!(global_def(&fa, &edges, 2, 0), Some(1));
}

#[test]
fn a_branch_can_return_the_callee_even_when_dead_after_call() {
    use DecodedOp::*;
    let fa = flow(&[
        GetGlobalById {
            dst: 1,
            atom: 1,
            ic: 0,
        },
        JFalse { cond: 0, target: 4 },
        Call0 { dst: 2, callee: 1 },
        Ret(2),
        Ret(1),
    ]);
    assert!(!callee_only(&fa, 0, 1));
}

#[test]
fn private_cell_created_in_loop_does_not_change_the_external_entry() {
    use DecodedOp::*;
    let fa = flow(&[
        NewCell { dst: 2, src: 0 },
        StoreCell { cell: 2, val: 1 },
        JTrue { cond: 1, target: 0 },
        Ret(0),
    ]);
    assert!(!crate::typed_cells::PrivateCells::new(&fa).is_cand(2));
}

#[test]
fn propagate_receiver_through_calls_and_back_through_returns() {
    // Four calls down, four returns up. A four-pass whole-graph solver
    // discards all the facts just as the first return becomes known.
    let emit = |additional_call: &str| {
        let source = format!(
            r#"
            function Box(v) {{ this.v = v; }}
            function end(x) {{ return x; }}
            function relay(x) {{ return end(x); }}
            function middle(x) {{ return relay(x); }}
            function pass(x) {{ return middle(x); }}
            Box.prototype.run = function(n, other) {{
                var sum = 0;
                while (n > 0) {{
                    var box = pass(this);
                    {additional_call}
                    sum = sum + box.v;
                    n = n - 1;
                }}
                return sum;
            }};
            print(new Box(7).run(200000, {{v: 9}}));
            "#,
        );
        let ibc = compile_source(
            &source,
            &CompileOptions { is_script: true, ..Default::default() },
        ).unwrap();
        let c = crate::emit_c_module(&ibc).unwrap();
        assert!(c.contains("ibex_aot_ty_root_6("));
        c
    };
    // Both lean and general copies can load the field directly. Another
    // call with an unknown argument must revoke that proof in both copies.
    let direct = emit("");
    assert!(!direct.contains("!=ctx->root_tv"));
    assert_eq!(emit("if (n === 1) box = pass(other);").matches("!=ctx->root_tv").count(), 2);
}
