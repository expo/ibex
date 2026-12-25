//! @ref LLP 0037.000#79 — preserve the real stack at every observable boundary.
use super::*;
use ibex_aot::analyze::{DecodedOp, analyze_function};

#[test]
fn reverse_push_keeps_records_and_charges_each_completed_iteration() {
    let ibc = compile_js(
        r#"
function expand(stack, row) {
    let {group, token, input} = row;
    for (let i = input.length - 1; i >= 0; i--)
        stack.push({group, token, item:input[i]});
    return function(next) {
        if (next) { group = token; token = input; input = next; }
        return input;
    };
}
const key = {}, dst = [key], items = [key, "b", "c", "d"];
const data = {group:"a", token:key, input:items};
let good = 0;
for (let n = 0; n < 30; n++) {
    const read = expand(dst, data);
    if (read() !== items || dst.length !== 5 || dst[1] === dst[2] ||
        dst[1].item !== "d" || dst[2].item !== "c" || dst[3].item !== "b" ||
        dst[4].item !== key || dst[4].group !== "a" || dst[4].token !== key) throw 9;
    while (dst.length > 1) dst.pop();
    good++;
}
// A boxed number in the middle requires ordinary allocation after a prefix.
expand(dst, {input:[key,-0,key]});
const alias = [key,"b"];
expand(alias, {input:alias});
print(good, dst.length, 1 / dst[2].item, alias.length, alias[2].item, alias[3].item === key);
let log = "";
const observed = [key], changed = [4,5,key];
Object.defineProperty(changed, 1, {get() {
    log += "g";
    observed.push = function(v) { log += "p" + v.item; };
    return 7;
}});
expand(observed, {input:changed});
const trapped = [key], throwing = [4,5,key];
Object.defineProperty(throwing, 1, {get() { log += "x"; throw 43; }});
try { expand(trapped, {input:throwing}); } catch (e) { log += e; }
print(log, observed.length, observed[2].item, trapped.length, trapped[1].item === key);
const saved = Array.prototype.push, other = [key], receiver = [key];
Array.prototype.push = saved.bind(other);
expand(receiver, {input:[key,"c"]});
Array.prototype.push = saved;
const hole = [key], sparse = [key,,"d"];
expand(hole, {input:sparse});
print(receiver.length, other.length, other[1].item, hole.length, hole[2].item);
"#,
    );
    let view = ibex_bc::verify_module_header(&ibc).unwrap();
    let id = (0..view.header.num_functions)
        .find(|&id| {
            view.string_to_rust(view.function_meta(id).unwrap().name_str)
                .as_deref()
                == Some("expand")
        })
        .unwrap();
    let f = analyze_function(&view, id).unwrap();
    let mut feedback = ibex_aot::PgoFeedback {
        module_hash: ibex_aot::fnv1a64(&ibc),
        ..Default::default()
    };
    for i in &f.insts {
        if let DecodedOp::GetById { ic, atom, .. } = i.op
            && view.string_to_rust(atom.into()).as_deref() == Some("push")
        {
            feedback
                .ic_kinds
                .insert((id, ic), ibex_aot::IcFeedbackKind::NonObjOrOther);
        }
    }
    let marker = "budget -= last.done;";
    assert!(!ibex_aot::emit_c_module(&ibc).unwrap().contains(marker));
    let options = ibex_aot::EmitOptions {
        pgo_feedback: Some(Arc::new(feedback)),
        ordinary: true,
        ..Default::default()
    };
    let code = ibex_aot::emit_c_module_with_options(&ibc, &options).unwrap();
    assert!(
        code.contains(marker),
        "{:?}",
        f.insts.iter().map(|i| i.op).collect::<Vec<_>>()
    );
    let traced = code.replace(
        marker,
        r#"budget -= last.done; if (last.done > 1u) fputs("reverse batch\n", stderr);"#,
    );
    let expected = run_interpreted(&ibc, false, false);
    assert_eq!(
        expected.0,
        "30 4 -Infinity 4 b true\ngp4x43 3 7 2 true\n1 3 c 4 undefined"
    );
    let dir = TempDir::new("reverse-push");
    let bin = dir.path().join("reverse").with_extension(EXE_EXTENSION);
    ibex_aot::link_c_with_runtime(
        &format!("#include <stdio.h>\n{traced}"),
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
    assert!(events.matches("reverse batch").count() > 20, "{events}");
    for stress in [false, true] {
        assert_eq!(run_aot_bin(&bin, stress, None, false), expected);
    }
    for grant in [1, 2, 3, 5, 17, 64] {
        assert_eq!(
            run_aot_bin(&bin, false, Some(grant), false),
            run_step_fuel_interp(&ibc, grant, false),
            "grant {grant}"
        );
    }
}
