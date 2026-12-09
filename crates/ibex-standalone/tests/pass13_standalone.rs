#![cfg(feature = "builder")]
//! Pass 13 `ibex-standalone` first-party `.ibx.ts` nativization fence regression tests (C8).

use ibex_standalone::native_resolver::{
    IbxLinkMode, NativeCompileResult, compile_entry_native_with_mode,
};
use std::path::{Path, PathBuf};

struct TempDir(PathBuf);
impl TempDir {
    fn new(tag: &str) -> Self {
        let p = std::env::temp_dir().join(format!(
            "ibex_pass13_c8_{tag}_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&p).unwrap();
        Self(p)
    }
    fn path(&self) -> &Path {
        &self.0
    }
}
impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

const LEAF_SRC: &str = r#"
import { certify, type i32 } from "@ibex/prelude";
export function addOne(x: i32): i32 {
    certify("no-alloc", "no-trap", "terminates", "bit-exact");
    return (x + 1) | 0;
}
"#;

#[test]
fn c8_nativizes_named_first_party_app_and_blocks_node_modules_even_named_app() {
    let td = TempDir::new("fence");

    // 1. First-party app WITH `"name": "my-real-cli"` in package.json MUST nativize its own `.ibx.ts` leaf!
    let app_dir = td.path().join("named_app");
    std::fs::create_dir_all(&app_dir).unwrap();
    std::fs::write(app_dir.join("package.json"), r#"{"name": "my-real-cli", "type": "module"}"#)
        .unwrap();
    std::fs::write(app_dir.join("local.ibx.ts"), LEAF_SRC).unwrap();
    let app_entry = app_dir.join("index.ts");
    std::fs::write(
        &app_entry,
        r#"import { addOne } from "./local.ibx.ts"; console.log(addOne(41));"#,
    )
    .unwrap();
    let NativeCompileResult::Compiled(out1) =
        compile_entry_native_with_mode(&app_entry, false, IbxLinkMode::AotSeam)
            .expect("named first-party app should compile")
    else {
        panic!("expected native compilation for named first-party app");
    };
    assert_eq!(
        out1.ibx_leaves.len(),
        1,
        "first-party `.ibx.ts` leaf inside a package.json with a real name MUST be nativized"
    );

    // 2. Third-party `node_modules` leaves MUST NEVER be nativized — even if the package omits
    //    `package.json` OR explicitly sets `"name": "app"`!
    let nm_dir = td.path().join("nm_app");
    let pkg_noname = nm_dir.join("node_modules").join("no-pkg-json");
    let pkg_spoof = nm_dir.join("node_modules").join("spoof-app");
    std::fs::create_dir_all(&pkg_noname).unwrap();
    std::fs::create_dir_all(&pkg_spoof).unwrap();
    std::fs::write(pkg_noname.join("leaf.ibx.ts"), LEAF_SRC).unwrap();
    std::fs::write(pkg_spoof.join("package.json"), r#"{"name": "app", "type": "module"}"#)
        .unwrap();
    std::fs::write(pkg_spoof.join("leaf.ibx.ts"), LEAF_SRC).unwrap();
    let nm_entry = nm_dir.join("index.ts");
    std::fs::write(
        &nm_entry,
        r#"
        import { addOne as a } from "no-pkg-json/leaf.ibx.ts";
        import { addOne as b } from "spoof-app/leaf.ibx.ts";
        console.log(a(1) + b(2));
        "#,
    )
    .unwrap();
    let NativeCompileResult::Compiled(out2) =
        compile_entry_native_with_mode(&nm_entry, false, IbxLinkMode::AotSeam)
            .expect("node_modules leaves should compile to JS fallback")
    else {
        panic!("expected native compilation for node_modules app");
    };
    assert_eq!(
        out2.ibx_leaves.len(),
        0,
        "third-party `node_modules` `.ibx.ts` leaves must NEVER be nativized (even without package.json or with name=\"app\")"
    );
}
