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
            if path.ends_with(ibex_aot::AOT_RT_LIB_NAME) {
                return own_link(&path);
            }
        }
    }
    panic!(
        "Cargo did not report a usable {}",
        ibex_aot::AOT_RT_LIB_NAME
    );
}

/// Every `cargo build` removes this file and links it again, even with nothing to compile. Tests
/// that start their own binary run such builds while others link, so give this process a name
/// that Cargo doesn't touch.
fn own_link(library: &Path) -> PathBuf {
    let links = Path::new(env!("CARGO_TARGET_TMPDIR")).join("aot-rt");
    // Links of finished runs would keep every old build of this large file on disk.
    let stale = |e: &std::fs::DirEntry| e.metadata().and_then(|m| m.modified())
        .is_ok_and(|t| t.elapsed().is_ok_and(|d| d.as_secs() > 3 * 3600));
    for old in std::fs::read_dir(&links).into_iter().flatten().flatten().filter(stale) {
        let _ = std::fs::remove_dir_all(old.path());
    }
    let dir = links.join(std::process::id().to_string());
    // An earlier process can have used the same ID.
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let own = dir.join(ibex_aot::AOT_RT_LIB_NAME);
    for _ in 0..200 {
        if std::fs::hard_link(library, &own).is_ok() || std::fs::copy(library, &own).is_ok() {
            return own;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    panic!("{} is missing after a successful build", library.display());
}
