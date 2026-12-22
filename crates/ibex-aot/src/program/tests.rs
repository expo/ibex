use super::*;
use ibex_compile::{CompileOptions, compile_source};

fn script(src: &str) -> Vec<u8> {
    compile_source(
        src,
        &CompileOptions {
            is_script: true,
            ..Default::default()
        },
    )
    .unwrap()
}

#[test]
fn link_before_admission_and_ignore_unbound_or_invalid_edges() {
    let bytes =
        script("function wrapper(f,x){return f(x,x)} function g(x){return x.v} wrapper(g,{});");
    let view = ibex_bc::verify_module_header(&bytes).unwrap();
    let graph = Program::analyze(&view, None).unwrap();
    let body = graph
        .bodies
        .iter()
        .find(|b| b.meta.num_params == 2)
        .unwrap();
    let id = body.fn_id;
    let calls = &graph.functions[id as usize].calls;
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0].site.args, vec![1, 1]);
    assert!(calls[0].prediction.is_none());
    let op = &body.insts[calls[0].index];
    let end = (op.pc + op.len - 1) as u32;
    let target = graph
        .bodies
        .iter()
        .find(|b| b.meta.num_params == 1)
        .unwrap()
        .fn_id;
    let mut p = PgoFeedback::default();
    for (hash, pc, to) in [
        (0, end, target),
        (graph.digest ^ 1, end, target),
        (graph.digest, end, u32::MAX),
        (graph.digest, end - 1, target),
        (graph.digest, end, target),
    ] {
        p.module_hash = hash;
        p.mono_calls = BTreeMap::from([((id, pc), (to, 42))]);
        let linked = Program::analyze(&view, Some(&p)).unwrap();
        let f = &linked.functions[id as usize];
        let predicted = hash == graph.digest && pc == end && to == target;
        assert_eq!(
            f.calls[0].prediction,
            predicted.then_some(Prediction::Profile(target))
        );
        assert_eq!(f.calls[0].hits, if predicted { 42 } else { 0 });
        assert_eq!(f.effects, Effects::UNKNOWN);
        assert_eq!(f.guarded.writes == 0, predicted);
    }
}

#[test]
fn recursive_groups_propagate_sibling_effects_in_both_directions() {
    let mut functions: Vec<_> = (0..4)
        .map(|i| Summary {
            calls: vec![Edge {
                index: 0,
                site: CallSite {
                    dst: 0,
                    args: vec![],
                    target: Some(1),
                    receiver: None,
                    lookup: None,
                },
                prediction: Some(Prediction::Profile((i + 1) % 4)),
                hits: 1,
            }],
            ..Default::default()
        })
        .collect();
    functions[0].guarded.reads = Locations::BUFFERS;
    functions[1].guarded.writes = Locations::CAPTURES;
    functions[2].guarded.collects = true;
    functions[3].guarded.suspends = true;
    propagate(&mut functions);
    for f in functions {
        assert!(f.guarded.collects && f.guarded.suspends);
        assert_eq!(f.guarded.writes, Locations::CAPTURES);
        assert_eq!(f.guarded.reads, Locations::BUFFERS);
    }
}

#[test]
fn calls_preserve_distinct_receiver_and_live_argument_order() {
    let site = CallSite::at(&Inst {
        pc: 0,
        len: 4,
        op: Call {
            dst: 1,
            base: 3,
            argc: 4,
        },
    })
    .unwrap();
    assert_eq!((site.target, site.receiver), (Some(3), Some(4)));
    assert_eq!(site.args, [5, 6, 7, 8]);
    let site = CallSite::at(&Inst {
        pc: 9,
        len: 7,
        op: CallProp2 {
            dst: 2,
            obj: 3,
            atom: 19,
            ic: 2,
            a0: 4,
            a1: 3,
        },
    })
    .unwrap();
    assert_eq!(
        (site.target, site.receiver, site.lookup),
        (None, Some(3), Some((19, 2)))
    );
    assert_eq!(site.args, [4, 3]);
}

#[test]
fn numeric_hints_cannot_eliminate_to_primitive() {
    for op in [
        AddI8N {
            dst: 0,
            src: 1,
            imm: 1,
        },
        JLeN {
            a: 0,
            b: 1,
            target: 3,
        },
    ] {
        let (full, guarded) = Effects::of(&Inst { pc: 9, len: 4, op });
        assert_eq!(full, Effects::UNKNOWN);
        assert!(!guarded.calls);
        assert_eq!(guarded.suspends, op.jump_target().is_some());
    }
}

#[test]
fn captured_method_prediction_reaches_a_loop_with_no_training() {
    let bytes = script(
        "function make() { function visit(x){x.n++; return x.n*x.v} return function sum(a){let s=0;for(let i=0;i<a.length;i++)s+=visit(a[i]);return s} } make()([{n:0,v:2}])",
    );
    let view = ibex_bc::verify_module_header(&bytes).unwrap();
    let g = Program::analyze(&view, None).unwrap();
    let f = g.bodies.iter().find(|b| b.has_loops).unwrap();
    let edge = &g.functions[f.fn_id as usize].calls[0];
    let Some(Prediction::Capture(target)) = edge.prediction else {
        panic!("lost loop-invariant target: {edge:?}");
    };
    assert_eq!(
        view.string_to_rust(g.bodies[target as usize].meta.name_str)
            .unwrap(),
        "visit"
    );
}
