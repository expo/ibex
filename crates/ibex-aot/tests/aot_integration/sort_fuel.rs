//! @ref LLP 0037.000#115 — every full 1024-element block precedes the first comparison.
use super::*;

#[test]
fn sort_charges_collection_once_across_refills_and_throws() {
    let ibc = compile_js(include_str!("../fixtures/sort_fuel.js"));
    let dir = TempDir::new("sort-fuel");
    let bin = dir.path().join("sort").with_extension(EXE_EXTENSION);
    let n = ibex_bc::verify_module_header(&ibc)
        .unwrap()
        .header
        .num_functions;
    compile_aot_binary_with_emit(
        &ibc,
        &bin,
        &CompileAotOptions {
            rt_lib_path: Some(ensure_aot_rt_lib()),
            ..Default::default()
        },
        &EmitOptions {
            compile_mask: Some(vec![false; n as usize]),
            ..Default::default()
        },
    )
    .unwrap();
    // A hard limit takes the rooted Rust traversal, unlimited dispatch
    // admits the C sort. The comparator must throw only once in both.
    let observe = |args: &[&str]| {
        let result = Command::new(&bin)
            .args(args)
            .arg("--print-fuel")
            .output()
            .unwrap();
        assert!(result.status.success(), "{result:?}");
        assert_eq!(
            String::from_utf8_lossy(&result.stdout).trim(),
            "stop3:1,1023,stop3:1,1024,stop3:1,1025,stop3:1,2048,stop3:1,3072,stop3:1,4096"
        );
        parse_fuel_from_stderr(&String::from_utf8_lossy(&result.stderr)).0
    };
    let fuel = observe(&["--fuel", "10000000"]);
    assert_eq!(observe(&[]), fuel);
    for step in ["4096", "31"] {
        assert_eq!(observe(&["--step-fuel", step]), fuel);
    }
    let exhausted = Command::new(&bin)
        .arg("--fuel")
        .arg((fuel - 1).to_string())
        .output()
        .unwrap();
    assert_eq!(exhausted.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&exhausted.stderr).contains("budget exceeded"));
}
