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

fn named(view: &ModuleView<'_>, graph: &Program, name: &str) -> u32 {
    graph
        .bodies
        .iter()
        .find(|b| view.string_to_rust(b.meta.name_str).as_deref() == Some(name))
        .unwrap_or_else(|| panic!("missing function {name}"))
        .fn_id
}

#[test]
fn origins_through_returns_captures_and_arguments_do_not_suppress_effects() {
    let bytes = script(
        r#"
      function produce(offset) {
        function plus(x) {return x+offset}
        return plus;
      }
      function receive(cb,x) {return cb(x)}
      function route(n) {
        let x=produce(n);
        return function inner(a){return receive(x,a)};
      }
      route(3)(1);route(7)(2);
    "#,
    );
    let view = ibex_bc::verify_module_header(&bytes).unwrap();
    let base = Program::analyze(&view, None).unwrap();
    let graph = Program::link(&view, None).unwrap();
    let caller = named(&view, &graph, "receive");
    let target = named(&view, &graph, "plus");
    let summary = &graph.functions[caller as usize];
    assert_eq!(
        summary.calls[0].prediction,
        Some(Prediction::Origin(target))
    );
    assert_eq!(summary.calls[0].hits, 0);
    assert_eq!(summary.effects, Effects::UNKNOWN);
    for (a, b) in graph.functions.iter().zip(base.functions) {
        assert_eq!(a.effects, b.effects);
        assert_eq!(a.guarded, b.guarded);
    }

    let inst = &graph.bodies[caller as usize].insts[summary.calls[0].index];
    let key = (caller, (inst.pc + inst.len - 1) as u32);
    let other = named(&view, &graph, "route");
    let mut feedback = PgoFeedback {
        module_hash: graph.digest,
        ..Default::default()
    };
    feedback.mono_calls.insert(key, (other, 17));
    let entry = |p: &PgoFeedback| {
        let g = Program::link(&view, Some(p)).unwrap();
        let edge = &g.functions[caller as usize].calls[0];
        (edge.prediction, edge.hits)
    };
    assert_eq!(entry(&feedback), (Some(Prediction::Profile(other)), 17));
    feedback.module_hash ^= 1;
    assert_eq!(entry(&feedback), (Some(Prediction::Origin(target)), 0));
}

#[test]
fn origins_keep_array_indices_and_recursive_joins_distinct() {
    let bytes = script(
        r#"
        function left(x) {return x+3}
        function right(x) {return x+4}
        function run(cb,n,x) {
            if (n) return run(cb,n-1,x);
            return cb(x)
        }
        function pick(items,flag) {
            let k=items[0];
            if (flag) k=items[0];
            return run(k,2,1)
        }
        pick([left,right],true);
    "#,
    );
    let view = ibex_bc::verify_module_header(&bytes).unwrap();
    let graph = Program::link(&view, None).unwrap();
    let site = &graph.functions[named(&view, &graph, "run") as usize].calls[1];
    assert_eq!(
        site.prediction,
        Some(Prediction::Origin(named(&view, &graph, "left")))
    );
}

#[test]
fn origins_can_follow_methods_on_new_instances() {
    let bytes = script(
        r#"
        class C {
            m(x){return this.factor(x)}
            factor(x){return x*2}
        }
        function run(instance){return instance.m(3)}
        run(new C());
    "#,
    );
    let view = ibex_bc::verify_module_header(&bytes).unwrap();
    let graph = Program::link(&view, None).unwrap();
    for (from, to) in [("run", "m"), ("m", "factor")] {
        let edge = &graph.functions[named(&view, &graph, from) as usize].calls[0];
        assert_eq!(
            edge.prediction,
            Some(Prediction::Origin(named(&view, &graph, to)))
        );
    }
}

#[test]
fn origins_reject_disagreement_and_widened_values() {
    for calls in ["run(a);run(b);", "run(a);run(b);run(c);run(d);run(e);"] {
        let bytes = script(&format!(
            r#"
            function run(cb){{return cb()}}
            function a(){{}} function b(){{}} function c(){{}} function d(){{}} function e(){{}}
            {calls}
        "#
        ));
        let view = ibex_bc::verify_module_header(&bytes).unwrap();
        let graph = Program::link(&view, None).unwrap();
        let edge = &graph.functions[named(&view, &graph, "run") as usize].calls[0];
        assert_eq!(edge.prediction, None);
        assert_eq!(edge.hits, 0);
        let choices = &graph.functions[named(&view, &graph, "run") as usize].alternatives;
        if calls.contains("run(e)") {
            assert!(choices.is_empty());
        } else {
            let targets = [named(&view, &graph, "a"), named(&view, &graph, "b")];
            assert_eq!(choices.values().next().unwrap().as_ref(), targets);
        }
    }
}

#[test]
fn origins_separate_the_boxed_cells_in_a_spilled_frame() {
    // Force the compiler to build fresh one-element boxes in a counted
    // loop. A different callback must reach each of the 212 call sites.
    let mut src = String::from("function setup(){");
    for k in 0..212 {
        src.push_str(&format!("var v{k}=function c{k}(){{return {k}}};"));
    }
    src.push_str("function use(){");
    for k in 0..212 {
        src.push_str(&format!("v{k}();"));
    }
    src.push_str("} use();");
    for k in 0..212 {
        src.push_str(&format!("v{k}=null;"));
    }
    src.push_str("} setup()");
    let bytes = script(&src);
    let view = ibex_bc::verify_module_header(&bytes).unwrap();
    let graph = Program::link(&view, None).unwrap();
    let setup = &graph.bodies[named(&view, &graph, "setup") as usize];
    assert!(
        setup
            .insts
            .iter()
            .any(|i| matches!(i.op, IncAndJLessN { .. }))
    );
    let caller = named(&view, &graph, "use");
    let calls = &graph.functions[caller as usize].calls;
    assert_eq!(calls.len(), 212);
    for (k, edge) in calls.iter().enumerate() {
        let target = named(&view, &graph, &format!("c{k}"));
        assert_eq!(edge.prediction.map(Prediction::id), Some(target));
    }
}
