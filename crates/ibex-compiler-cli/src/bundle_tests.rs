use super::*;
use ibex_bc::{IBXB_MAGIC, decode_ibxb, format::IBC_MAGIC};

struct Cleanup(PathBuf);

impl Drop for Cleanup {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn temp_dir(tag: &str) -> (PathBuf, Cleanup) {
    let dir = std::env::temp_dir().join(format!("ibex3c-bundle-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir(&dir).unwrap();
    let cleanup = Cleanup(dir.clone());
    (dir, cleanup)
}

fn parse(args: &[&str]) -> Result<Option<Arguments>, String> {
    arguments(args.iter().map(OsString::from))
}

#[test]
fn bundle_flag_requires_script_and_rejects_incompatible_modes() {
    let parsed = parse(&["app.js", "--script", "--bundle", "-o", "app.ibc"])
        .unwrap()
        .unwrap();
    assert!(parsed.script);
    assert!(parsed.bundle);

    assert!(parse(&["app.js", "--bundle", "-o", "app.ibc"]).is_err());
    for bad in [
        &["app.js", "--script", "--bundle", "--aot", "-o", "app"][..],
        &["app.js", "--script", "--bundle", "--aot-report"][..],
        &["app.js", "--script", "--bundle", "--aot-report-json"][..],
        &["app.js", "--script", "--bundle", "--aot-text-report"][..],
        &["app.js", "--script", "--bundle", "--return-exports", "-o", "a.ibc"][..],
        &["app.js", "--script", "--bundle", "--disasm", "-o", "a.ibc"][..],
        &["app.js", "--script", "--bundle", "--emit-c", "a.c"][..],
        &["app.js", "--script", "--bundle", "--emit-obj", "a.o"][..],
        &["app.js", "--script", "--bundle", "--emit-dts", "a.d.ts", "-o", "a.ibc"][..],
        &["app.js", "--script", "--bundle", "--boundary-report-json", "-o", "a.ibc"][..],
    ] {
        assert!(parse(bad).is_err(), "expected error for {bad:?}");
    }
}

#[test]
fn script_file_preserves_typescript_extension_and_relative_dynamic_import() {
    let (dir, _cleanup) = temp_dir("ts-script");
    let dep = dir.join("dep.ts");
    let entry = dir.join("entry.ts");
    let out = dir.join("out.ibc");
    std::fs::write(&dep, "export const v: number = 7;\n").unwrap();
    std::fs::write(
        &entry,
        "const x: number = 1; globalThis.__out = x; globalThis.__p = import('./dep.ts');\n",
    )
    .unwrap();

    // Without `--typescript` and with both `--script` alone and `--script --bundle`,
    // `compile_file` must run first so `.ts` syntax and relative dynamic imports keep working.
    for with_bundle in [false, true] {
        let mut raw = vec![entry.to_str().unwrap(), "--script", "-o", out.to_str().unwrap()];
        if with_bundle {
            raw.push("--bundle");
        }
        let cfg = parse(&raw).unwrap().unwrap();
        run(cfg).unwrap();
        let bytes = std::fs::read(&out).unwrap();
        assert_eq!(&bytes[..4], &IBC_MAGIC);
        ibex_bc::verify_module_header(&bytes).unwrap();
    }
}

#[test]
fn script_without_bundle_still_errors_on_max_functions_while_bundle_emits_ibxb() {
    let (dir, _cleanup) = temp_dir("overflow");
    let input = dir.join("metro.js");
    let out = dir.join("metro.ibc");
    // 8,200 tiny __d(...) functions exceed default max_functions (8,192).
    let mut src = String::from("var mods = {};\nfunction __d(f, id) { mods[id] = f; }\n");
    for i in 0..8_200 {
        use std::fmt::Write as _;
        let _ = writeln!(src, "__d(function() {{ return {i}; }}, {i}, []);");
    }
    std::fs::write(&input, &src).unwrap();

    // Default `--script` (without `--bundle`) must still fail with E_TOO_MANY_FUNCTIONS.
    let plain = parse(&[input.to_str().unwrap(), "--script", "-o", out.to_str().unwrap()])
        .unwrap()
        .unwrap();
    let err = run(plain).expect_err("plain --script must not silently switch to IBXB");
    assert!(
        err.diagnostics.iter().any(|d| d.code == "E_TOO_MANY_FUNCTIONS"),
        "unexpected error: {}",
        err.message
    );

    // Explicit `--script --bundle` splits and emits a valid IBXB v1 container.
    let bundled = parse(&[
        input.to_str().unwrap(),
        "--script",
        "--bundle",
        "-o",
        out.to_str().unwrap(),
    ])
    .unwrap()
    .unwrap();
    run(bundled).unwrap();
    let bytes = std::fs::read(&out).unwrap();
    assert_eq!(&bytes[..4], &IBXB_MAGIC);
    let chunks = decode_ibxb(&bytes).expect("valid IBXB v1");
    assert!(chunks.len() >= 2);
    for chunk in chunks {
        ibex_bc::verify_module_header(chunk).expect("valid IBC0 chunk");
    }
}
