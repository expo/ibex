use super::*;

#[test]
fn indexed_leaf_guards_callee_and_preserves_fuel() {
    let ibc = compile_ts(include_str!("../fixtures/indexed_leaf.js"));
    let code = ibex_aot::emit_c_module(&ibc).unwrap();
    let view = ibex_bc::verify_module_header(&ibc).unwrap();
    let clamp = (0..view.header.num_functions).find(|&id| {
        view.function_meta(id).and_then(|m| view.string_entry(m.name_str))
            .is_some_and(|s| s.raw == b"clamp")
    }).unwrap();
    assert!(code.contains(&format!("_fast_leaf_{clamp}(vm, cage,")));
    assert!(code.matches("/* indexed call loop */").count() >= 3);
    assert!(code.contains("int64_t _ic = _keep"));
    assert!(code.contains("_max_index + 2u >= _len"));
    assert!(code.contains("_largest + 1u >= _len"));
    assert!(code.contains("static inline int ibex_aot_read_"));
    assert!(code.contains("static inline int ibex_aot_write_"));
    assert!(code.contains("if (_ic >= _bound)"));
    assert!(code.contains("if ((uint64_t)_key >= _len) break;"));
    assert!(code.contains("_right >>= 1u;"));
    assert!(code.contains("_right >>= 3u;"));
    assert!(!code.contains("_right >>= 2u;"));
    assert!(code.matches("/* indexed numeric update */").count() >= 3);
    let (expected, fuel) = run_interpreted(&ibc);
    let dir = TempDir::new("indexed_leaf");
    let bin = dir.path().join("indexed").with_extension(EXE_EXTENSION);
    compile_aot_binary(
        &ibc,
        &bin,
        &CompileAotOptions {
            rt_lib_path: Some(ensure_aot_rt_lib()),
            ubsan: true,
            ..Default::default()
        },
    ).unwrap();
    for step in [None, Some("1"), Some("2"), Some("3"), Some("7"), Some("17"), Some("63"), Some("137")] {
        let mut cmd = Command::new(&bin);
        if let Some(n) = step {
            cmd.args(["--step-fuel", n]);
        }
        if step == Some("17") {
            cmd.env("IBEX_GC_STRESS", "1");
        }
        let result = cmd.arg("--print-fuel").output().unwrap();
        let err = String::from_utf8_lossy(&result.stderr);
        assert!(result.status.success(), "{err}");
        assert_eq!(String::from_utf8_lossy(&result.stdout).trim(), expected);
        assert_eq!(parse_fuel(&err).0, fuel);
    }
}
