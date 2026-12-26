//! @ref LLP 0037.000#76 — the returned array is observable, including on a later throw.
use super::*;
use ibex_aot::analyze::{DecodedOp, analyze_function};

#[test]
fn singleton_projection_keeps_identity_and_retries_before_effects() {
    let ibc = compile_js(
        r#"
function project(rows) { return rows.map(row => row.payload); }
function run(fn, rows) { return fn(rows); }
const token = {}, row = {payload:token}, rows = [row], log = [];
for (let i = 0; i < 30; ++i) {
    const a = run(project, rows), b = run(project, rows);
    if (a === b || a === rows || a.length !== 1 || a[0] !== token) throw 1;
    a[0] = 7;
    if (b[0] !== token || row.payload !== token) throw 2;
}
row.payload = -0;
log.push(1 / run(project, rows)[0]);
row.payload = 3;
log.push(run(project, [row,row]).join(":"), run(project, []).length);
const sparse = run(project, new Array(1));
log.push(sparse.length, 0 in sparse);
let count = 0;
const getter = {get payload() { count++; return 31; }};
log.push(run(project, [getter])[0], count);
try { run(project, [{get payload() { count++; throw 42; }}]); }
catch (e) { log.push(e, count); }
const indexed = [row];
Object.defineProperty(indexed, 0, {get() { count++; return row; }});
log.push(run(project, indexed)[0], count);
log.push(run(() => [99], rows)[0]);
const saved = Array.prototype.map;
Array.prototype.map = function(cb) { count++; return [cb(row) + 1]; };
const changed = run(project, rows);
Array.prototype.map = saved;
log.push(changed[0], count);
print(log.join(","));
"#,
    );
    let view = ibex_bc::verify_module_header(&ibc).unwrap();
    let id = |name: &str| {
        (0..view.header.num_functions)
            .find(|&id| {
                view.string_to_rust(view.function_meta(id).unwrap().name_str)
                    .as_deref()
                    == Some(name)
            })
            .unwrap()
    };
    let caller = analyze_function(&view, id("run")).unwrap();
    let target = analyze_function(&view, id("project")).unwrap();
    let call = caller
        .insts
        .iter()
        .find(|i| matches!(i.op, DecodedOp::Call1 { .. }))
        .unwrap();
    let slot = target
        .insts
        .iter()
        .find_map(|i| match i.op {
            DecodedOp::GetById { ic, .. } => Some(ic),
            _ => None,
        })
        .unwrap();
    let mut feedback = ibex_aot::PgoFeedback {
        module_hash: ibex_aot::fnv1a64(&ibc),
        ..Default::default()
    };
    feedback.mono_calls.insert(
        (caller.fn_id, (call.pc + call.len - 1) as u32),
        (target.fn_id, 1000),
    );
    feedback.ic_kinds.insert(
        (target.fn_id, slot),
        ibex_aot::IcFeedbackKind::MonoOwnInline,
    );
    let options = ibex_aot::EmitOptions {
        pgo_feedback: Some(Arc::new(feedback)),
        ordinary: true,
        ..Default::default()
    };
    let marker = "ibex_aot_single_map(vm, fp,";
    assert!(!ibex_aot::emit_c_module(&ibc).unwrap().contains(marker));
    let code = ibex_aot::emit_c_module_with_options(&ibc, &options).unwrap();
    assert!(code.contains(marker));
    let trace = code.replace(
        "= result; --budget;",
        "= result; --budget; fputs(\"projected\\n\",stderr);",
    );
    let expected = run_interpreted(&ibc, false, false);
    assert_eq!(expected.0, "-Infinity,3:3,0,1,false,31,1,42,2,3,3,99,4,4");
    let dir = TempDir::new("singleton-projection");
    let bin = dir.path().join("project").with_extension(EXE_EXTENSION);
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
    assert!(events.matches("projected").count() > 30, "{events}");
    for stress in [false, true] {
        assert_eq!(run_aot_bin(&bin, stress, None, false), expected);
    }
    for grant in [1, 2, 3, 7, 31] {
        assert_eq!(
            run_aot_bin(&bin, false, Some(grant), false),
            run_step_fuel_interp(&ibc, grant, false),
            "grant {grant}"
        );
    }
}
