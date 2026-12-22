//! @ref LLP 0037.000#31 — keep Clang's flag probes valid under runtime PGO.

use std::env;
use std::path::PathBuf;

pub fn configure(build: &mut cc::Build, compiler: &cc::Tool, target: &str) {
    if !(compiler.is_like_clang() || compiler.is_like_clang_cl()) {
        return;
    }
    let mut profile = false;
    let mut suppressed = false;
    for arg in compiler.args() {
        let Some(arg) = arg.to_str() else { continue };
        let arg = arg.strip_prefix("/clang:").unwrap_or(arg);
        let (flag, path) = arg.split_once('=').unwrap_or((arg, "default.profdata"));
        match flag {
            "-fprofile-instr-use" | "-fprofile-use" => {
                // @ref LLP 0037.000#32 — retraining can replace a profile
                // without changing the command line Cargo remembers.
                let mut path = PathBuf::from(path);
                if flag == "-fprofile-use" && path.is_dir() {
                    path.push("default.profdata");
                }
                println!("cargo:rerun-if-changed={}", path.display());
                profile = true;
            }
            "-Wno-profile-instr-unprofiled" => suppressed = true,
            _ => {}
        }
    }
    if !profile || suppressed {
        return;
    }

    // cc probes each option in a fresh Build inheriting the flag environment,
    // but not .flag() calls. Any stderr marks that option unsupported. Extend
    // only this build's snapshot, keeping stale-profile diagnostics visible.
    let key = format!("CPPFLAGS_{target}");
    let mut flags = env::var_os(&key).unwrap_or_default();
    flags.push(if compiler.is_like_clang_cl() {
        " /clang:-Wno-profile-instr-unprofiled"
    } else {
        " -Wno-profile-instr-unprofiled"
    });
    build.set_envs_snapshot(env::vars_os().chain([(key.into(), flags)]));
}
