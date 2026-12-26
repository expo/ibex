//! Flags for the C compiler.
use crate::CompileAotOptions;
use std::process::Command;

#[cfg(all(target_arch = "aarch64", target_vendor = "apple"))]
fn is_apple_clang(cc: &str) -> bool {
    static CLANG: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    let ask = || {
        Command::new(cc)
            .arg("--version")
            .output()
            .is_ok_and(|out| out.stdout.starts_with(b"Apple clang"))
    };
    if cc == "clang" { *CLANG.get_or_init(ask) } else { ask() }
}

pub(crate) fn configure_cc_common(cmd: &mut Command, opts: &CompileAotOptions) {
    // @ref LLP 0007.024#22--o2-default-aot-optimization-level-cratesibex-aotsrclibrs — -O2 beats -O3 on speed, .text size, and compile time
    // UBSan verification builds compile at -O0 to avoid quadratic RAGreedy/UBSan compile blowup.
    cmd.arg("-std=gnu11")
        .arg(if opts.ubsan {
            "-O0"
        } else if opts.optimize_size {
            "-Os"
        } else {
            "-O2"
        })
        .arg("-ffp-contract=off")
        .arg("-fno-fast-math")
        // Clang merges sin(x) and cos(x) into one call with different rounding.
        .arg("-fno-builtin-sin")
        .arg("-fno-builtin-cos")
        .arg("-fno-unwind-tables")
        .arg("-fno-asynchronous-unwind-tables")
        .arg("-ffunction-sections")
        .arg("-fdata-sections")
        .arg("-Wall")
        .arg("-Wextra")
        .arg("-Wno-unused-label")
        .arg("-Wno-unused-variable")
        .arg("-Wno-unused-but-set-variable")
        .arg("-Wno-unused-parameter")
        .arg("-Wno-unused-function");
    if opts.ubsan {
        cmd.arg("-fsanitize=undefined")
            .arg("-fsanitize-trap=undefined")
            .arg("-DIBEX_AOT_CHECK_FACTS");
    }
    // Apple clang outlines repeated machine code on arm64 even at -O2, which puts extra calls on
    // hot paths: V8-v7 Crypto and EarleyBoyer lose about 25%.
    #[cfg(all(target_arch = "aarch64", target_vendor = "apple"))]
    if !opts.optimize_size && opts.cc.as_deref().is_none_or(|cc| !cc.contains("gcc")) {
        cmd.arg("-mno-outline");
        // It also compiles a whole function for size when its common return can be reached from an
        // unlikely branch.
        if is_apple_clang(opts.cc.as_deref().unwrap_or("clang")) {
            cmd.args(["-Xclang", "-fno-split-cold-code"]);
        }
    }
    if let Some(ref cpu) = opts.target_cpu {
        #[cfg(target_arch = "aarch64")]
        cmd.arg(format!("-mcpu={cpu}"));
        #[cfg(any(target_arch = "x86_64", target_arch = "x86"))]
        cmd.arg(format!("-march={cpu}"));
    }
}
