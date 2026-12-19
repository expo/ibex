//! Native compilation options for generated AOT modules.
use std::path::PathBuf;
use std::process::Command;

#[derive(Clone, Debug, Default)]
pub struct CompileAotOptions {
    /// Path to `libibex_aot_rt.a`. If `None`, searches `IBEX_AOT_RT_LIB` and adjacent build dirs.
    pub rt_lib_path: Option<PathBuf>,
    /// Optional path to keep the generated `.c` source file.
    pub emit_c_path: Option<PathBuf>,
    /// Enable Clang UBSan (`-fsanitize=undefined -fsanitize-trap=undefined`).
    pub ubsan: bool,
    /// Optional offline Clang instrumentation for generated C.
    pub clang_profile: Option<ClangProfile>,
    /// Compiler binary (defaults to `clang`).
    pub cc: Option<String>,
    /// Optional target CPU (`-mcpu=<cpu>` on arm64, `-march=<cpu>` on x86-64).
    pub target_cpu: Option<String>,
    /// Optimize standalone AOT binary for size (`-Os`, prefer `release-size` runtime, strip output).
    ///
    /// @ref LLP 0021.003#2-settled-scope-reduced-option-1a — release-size AOT runtime option
    pub optimize_size: bool,
    /// Disable content-addressed `.ibx.ts` leaf caching (`--no-cache`, `LLP 0026.003` §2.2).
    pub no_cache: bool,
}

/// Offline profile of the generated C code, independent of bytecode IC feedback.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ClangProfile {
    /// Run the resulting binary with LLVM_PROFILE_FILE, then merge with llvm-profdata.
    Generate,
    /// Rebuild with the indexed profile from an equivalent training build.
    Use(PathBuf),
}

impl CompileAotOptions {
    // @ref LLP 0004#settled-decisions-post-blind-panel — offline Clang profiling.
    // Clang prefixes static functions with their source basename. Keep the actual
    // temporary paths unique while giving each compilation unit a stable identity.
    pub(crate) fn configure_profile(&self, cmd: &mut Command, hash: u64, shard: Option<usize>) {
        let Some(profile) = &self.clang_profile else {
            return;
        };
        let unit = match shard {
            Some(i) => format!("ibex_{hash:016x}_shard_{i}.c"),
            None => format!("ibex_{hash:016x}.c"),
        };
        cmd.args(["-Xclang", "-main-file-name", "-Xclang", &unit]);
        match profile {
            ClangProfile::Generate => {
                cmd.arg("-fprofile-instr-generate");
            }
            ClangProfile::Use(path) => {
                let mut flag = std::ffi::OsString::from("-fprofile-instr-use=");
                flag.push(path);
                cmd.arg(flag)
                    .arg("-Werror=profile-instr-out-of-date")
                    .arg("-Werror=profile-instr-unprofiled");
            }
        }
    }
}
