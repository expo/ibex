use super::{compile_js, extract_fn_body, find_fn_id, verify_aot_parity};

#[test]
fn typed_filter_preserves_aliases_bounds_and_fuel() {
    let src = include_str!("../fixtures/index_filter.js");
    let c = verify_aot_parity("typed_filter", src, 5);
    let report = ibex_aot::analyze_module_report(&compile_js(src)).unwrap();
    let planned = report.functions.iter().flat_map(|f| &f.counted_loops)
        .filter(|lp| lp.kind == "typed_array_filter").count();
    assert_eq!(planned, 3);
    assert_eq!(c.matches("/* typed array filter */").count(), planned);
}

#[test]
fn loop_calls_preserve_unhinted_callback_dispatch() {
    let src = r#"function applyOne(f, x) { return f(x); }
function fold(f, g, n) {
  let total = 0;
  for (let i = 0; i < n; i++) {
    total += applyOne(f, i) + g(i) + f(i + 1) + g(i + 2);
    if (i === 2) g = Math.abs;
  }
  return total;
}
console.log(fold(x => x + 1, x => x * 4, 9));"#;
    let c = verify_aot_parity("four_calls", src, 3);
    let body = extract_fn_body(&c, find_fn_id(&compile_js(src), "fold"));
    assert!(body.contains("aot_reg_entry(vm") && body.contains("int _called = 0;"));
}
