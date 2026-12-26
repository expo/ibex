//! @ref LLP 0037.000#74 — force a mid-construction recovery and check both arms actually ran.
use super::*;

#[test]
fn getter_observes_original_order_and_partial_initialization() {
    check(false);
}

// @ref LLP 0037.000#77 — a miss must still expose the fully materialized frame.
#[test]
fn packed_builder_forwards_packed_fields_and_falls_back_to_the_real_call() {
    check(true);
}

fn check(inline: bool) {
    let ibc = compile_js(
        r#"
function record(left,right,object,n) {
    return {first:left.a, second:object, third:right.b, fourth:n, fifth:object, a:n, b:n, c:n, d:n};
}
function invoke(fn,l,r,t,n) { return fn(l,r,t,n); }
const obj = {}, left = {a:10}, right = {b:11};
let calls = 0, caught = 0, q;
for (let i = 0; i < 30; i++) q = invoke(record,left,right,obj,i);
const other = {get b() { calls++; left.a = 99; return 12; }};
const r = invoke(record,left,other,obj,-0);
try { invoke(record,left,{get b() { calls++; throw 5; }},obj,1); }
catch (e) { caught = e; }
const boxed = {b:1.75};
const saved = invoke(record,left,boxed,obj,1);
boxed.b = 3.75;
print(invoke(()=>({first:42}),left,right,obj,1).first, saved.third, q.fourth, r.first, q.third, r.second === r.fifth, 1/r.fourth, caught, calls,
      invoke(record,left,right,obj,1).fourth,r.third);
"#,
    );
    let expected = run_interpreted(&ibc, false, false);
    assert_eq!(expected.0, "42 1.75 29 10 11 true -Infinity 5 2 1 12");
    let c = if inline {
        profiled(&ibc)
    } else {
        ibex_aot::emit_c_module_with_options(&ibc, &ibex_aot::EmitOptions { ordinary: true, ..Default::default() }).unwrap()
    };
    assert_eq!(c.contains("/* packed builder */"), inline);
    assert!(c.contains("goto restore_record_"));
    let trace = c
        .replace(
            "=built; --budget;",
            "=built; --budget; fputs(\"inline\\n\",stderr);",
        )
        .replace(
            "goto restore_record_",
            "fputs(\"recover\\n\",stderr); goto restore_record_",
        )
        .replace("=record;", "=record; fputs(\"commit\\n\",stderr);");
    let dir = TempDir::new("materialize");
    let bin = dir.path().join("record").with_extension(EXE_EXTENSION);
    ibex_aot::link_c_with_runtime(
        &format!("#include <stdio.h>\n{trace}"),
        ibex_aot::fnv1a64(&ibc),
        &bin,
        &ensure_aot_rt_lib(),
        &CompileAotOptions {
            ubsan: true,
            ..Default::default()
        },
    )
    .unwrap();
    let run = Command::new(&bin).arg("--no-lockdown").output().unwrap();
    let events = String::from_utf8_lossy(&run.stderr);
    assert!(
        events.contains("recover")
            && events
                .matches(if inline { "inline" } else { "commit" })
                .count()
                > 20,
        "{events}"
    );
    for stress in [false, true] {
        assert_eq!(run_aot_bin(&bin, stress, None, false), expected);
    }
    for grant in [1, 2, 5, 17] {
        assert_eq!(
            run_aot_bin(&bin, false, Some(grant), false),
            run_step_fuel_interp(&ibc, grant, false)
        );
    }
}

fn profiled(ibc: &[u8]) -> String {
    use ibex_aot::analyze::{DecodedOp, analyze_function};
    let view = ibex_bc::verify_module_header(ibc).unwrap();
    let find = |name: &str| {
        let id = (0..view.header.num_functions)
            .find(|&id| {
                view.string_to_rust(view.function_meta(id).unwrap().name_str)
                    .as_deref()
                    == Some(name)
            })
            .unwrap();
        analyze_function(&view, id).unwrap()
    };
    let caller = find("invoke");
    let builder = find("record");
    let mut feedback = ibex_aot::PgoFeedback {
        module_hash: ibex_aot::fnv1a64(ibc),
        ..Default::default()
    };
    for i in caller.insts {
        if matches!(i.op, DecodedOp::Call { .. }) {
            feedback.mono_calls.insert(
                (caller.fn_id, (i.pc + i.len - 1) as u32),
                (builder.fn_id, 1000),
            );
        }
    }
    for i in builder.insts {
        if let DecodedOp::GetById { ic, .. } = i.op {
            feedback
                .ic_kinds
                .insert((builder.fn_id, ic), ibex_aot::IcFeedbackKind::MonoOwnInline);
        }
    }
    ibex_aot::emit_c_module_with_options(
        ibc,
        &ibex_aot::EmitOptions {
            pgo_feedback: Some(Arc::new(feedback)),
            ordinary: true,
            ..Default::default()
        },
    )
    .unwrap()
}
