//! @ref LLP 0004#runtime-selection-in-compiled-tests — link the runtime Cargo built for this checkout.
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;

pub(super) fn library(allow_override: bool) -> PathBuf {
    if allow_override
        && let Some(path) = std::env::var_os("IBEX_AOT_RT_LIB").map(PathBuf::from)
        && path.is_file()
    {
        return path;
    }
    static LIB: OnceLock<PathBuf> = OnceLock::new();
    LIB.get_or_init(build).clone()
}

fn build() -> PathBuf {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap();
    let output = Command::new(env!("CARGO"))
        .args([
            "build",
            "-p",
            "ibex-aot-rt",
            "--message-format=json-render-diagnostics",
        ])
        .current_dir(root)
        .stderr(std::process::Stdio::inherit())
        .output()
        .expect("failed to build ibex-aot-rt");
    assert!(output.status.success(), "cargo build -p ibex-aot-rt failed");

    // A workspace-local target/debug can hold a library from a different
    // checkout even after a successful build with a custom target directory.
    for line in output.stdout.split(|&c| c == b'\n') {
        let Ok(msg) = serde_json::from_slice::<serde_json::Value>(line) else {
            continue;
        };
        if msg["reason"] != "compiler-artifact" || msg["target"]["name"] != "ibex_aot_rt" {
            continue;
        }
        for file in msg["filenames"].as_array().unwrap() {
            let path = PathBuf::from(file.as_str().unwrap());
            if path.ends_with(ibex_aot::AOT_RT_LIB_NAME) && path.is_file() {
                return path;
            }
        }
    }
    panic!(
        "Cargo did not report a usable {}",
        ibex_aot::AOT_RT_LIB_NAME
    );
}
