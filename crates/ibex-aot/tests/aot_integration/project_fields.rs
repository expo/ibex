// @ref LLP 0037.000#66 — no partial copies, hidden callbacks or lost live registers.
use super::{assert_selected_fuel_parity, compile_js};

#[test]
fn project_own_fields_guards_and_fuel() {
    let src = include_str!("../fixtures/project_fields.js");
    let ibc = compile_js(src);
    let count = |ibc: &[u8]| {
        ibex_aot::emit_c_module(ibc)
            .unwrap()
            .matches("if (ibex_aot_project_fields(")
            .count()
    };
    assert_eq!(count(&ibc), 2);
    for changed in [
        src.replacen("source[name]", "source.z", 1),
        src.replacen("output[name]", "output.z", 1),
        src.replacen("captured[0].call(source", "captured[0].call(output", 1),
        src.replacen("output[name]", "log += name; output[name]", 1),
        src.replacen("const output = {};", "const output = {}; log = output;", 1),
        src.replacen("const name in", "var name in", 1).replacen(
            "return output;",
            "return name;",
            1,
        ),
    ] {
        assert_eq!(count(&compile_js(&changed)), 1);
    }
    let expected = "zy|zy|zy|zy|zy|zy|zy|zy|zy|zy|0|0|-0.5|b|4zx|b|5|ac|ac|caught|5|ackr|20|y|0";
    let unlocked = format!("{expected}|z|4|z|5");
    assert_selected_fuel_parity(
        &ibc,
        &[b"copy", b"filter"],
        &[(&[], expected), (&["--no-lockdown"], &unlocked)],
    );
}
