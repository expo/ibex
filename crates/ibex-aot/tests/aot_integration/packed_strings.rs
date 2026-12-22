//! @ref LLP 0037.000#110 — compare the whole flush and push paths under stress and finite fuel.
use super::*;

#[test]
fn packed_strings_keep_observable_writes_rebinding_traps_and_prefixes() {
    let ibc = compile_js(include_str!("../fixtures/packed_strings.js"));
    let generated = ibex_aot::emit_c_module(&ibc).unwrap();
    assert!(generated.contains("uint32_t n = ibex_try_append_inline_run("));
    assert!(generated.matches("if (ibex_aot_push_strings(").count() >= 3);
    assert_selected_fuel_parity(
        &ibc,
        &[b"push", b"flush", b"four", b"five", b"eight"],
        &[(
            &[],
            "235728|1634|163601234567|49107β|710|x12|2347|2551stop|6sabcDe77|61rabcde|1|partial3b|1|1|1|1|b2|6:e34|1b",
        )],
    );
}

#[test]
fn packed_strings_retry_growth_and_report_allocation_failure() {
    let ibc = compile_js(
        r#"
        function write(a) { return a.push("a", "b", "c", "d", "e"); }
        const values = ["seed"];
        for (let i = 0; i < 300000; ++i) write(values);
        console.log(values.length, values[1500000]);
        "#,
    );
    let dir = TempDir::new("packed-string-growth");
    let bin = dir.path().join("growth").with_extension(EXE_EXTENSION);
    compile_aot_binary(
        &ibc,
        &bin,
        &CompileAotOptions {
            rt_lib_path: Some(ensure_aot_rt_lib()),
            ..Default::default()
        },
    )
    .unwrap();
    let normal = Command::new(&bin).output().unwrap();
    assert!(normal.status.success(), "{normal:?}");
    assert_eq!(String::from_utf8_lossy(&normal.stdout).trim(), "1500001 e");
    let tight = Command::new(&bin)
        .args(["--max-heap-mb", "4"])
        .output()
        .unwrap();
    assert_eq!(tight.status.code(), Some(1), "{tight:?}");
    assert!(tight.stdout.is_empty());
    let diagnostic = String::from_utf8_lossy(&tight.stderr).to_ascii_lowercase();
    assert!(
        ["oom", "heap", "memory"]
            .iter()
            .any(|s| diagnostic.contains(s)),
        "{diagnostic}"
    );
}
