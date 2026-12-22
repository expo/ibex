use super::{assert_selected_fuel_parity, compile_js};

#[test]
fn numeric_interpolation_preserves_conversions_guards_and_fuel() {
    let ibc = compile_js(include_str!("../fixtures/numeric_text.js"));
    let code = ibex_aot::emit_c_module(&ibc).unwrap();
    assert_eq!(code.matches("/* numeric interpolation */").count(), 2);
    let expected = "0:-100|-2147483648:2147483647|8:3.125|NaN:Infinity|2147483648:9|1:5|10:obj|1|n=-1; 3|n=6; 4|2|stop|3";
    let changed = format!("{expected}|n=5; 12|n=7; 1|4");
    assert_selected_fuel_parity(
        &ibc,
        &[b"pair", b"render"],
        &[(&[], expected), (&["--no-lockdown"], &changed)],
    );
}

#[test]
fn guarded_math_output_preserves_fuel_and_replacements() {
    let ibc = compile_js(include_str!("../fixtures/numeric_output.js"));
    let generated = ibex_aot::emit_c_module(&ibc).unwrap();
    assert_eq!(generated.matches("/* numeric output loop */").count(), 4);
    assert_selected_fuel_parity(&ibc, &[b"samples", b"fold", b"quantize", b"scale"], &[
        (&[], "64|2|2|64|NaN|128|NaN|-1|6|-3|10|NaN|2.027264108692233"),
        (&["--no-lockdown"], "64|2|2|64|NaN|128|NaN|-1|6|-3|10|NaN|2.027264108692233|64|4|64"),
    ]);
}
