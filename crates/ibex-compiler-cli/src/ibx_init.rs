//! `ibex3c --ibx --init [dir]` zero-network project bootstrapper (`LLP 0020.028 §5.1`).
//!
//! Writes `@ibex/prelude` (real module-form `.d.ts` + `.mjs`) and `@ibex/std` (source-faithful
//! generic `.d.ts` + pure-Rust Oxc-stripped `.mjs` for all 10 embedded stdlib modules) into:
//! - `<dir>/node_modules/@ibex/` when `<dir>/package.json` does not exist (or `--node-modules` is set)
//! - `<dir>/.ibex/packages/@ibex/` when `<dir>/package.json` exists (package-manager-safe!)
//!
//! @ref LLP 0020.028#51-ibex3c---ibx---init-dir-cratesibex-compiler-clisrcibx_initrs--cratesibex-tssrcts_striprs — zero-network package-manager-safe init

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use ibex_ts::write_ibex_packages;

pub fn run_ibx_init(
    dir: Option<&Path>,
    force_node_modules: bool,
    json_out: bool,
) -> ExitCode {
    let target_dir = dir
        .map(Path::to_path_buf)
        .unwrap_or_else(|| PathBuf::from("."));
    let has_pkg_json = target_dir.join("package.json").exists();
    let use_node_modules = force_node_modules || !has_pkg_json;
    let packages_root = if use_node_modules {
        target_dir.join("node_modules")
    } else {
        target_dir.join(".ibex").join("packages")
    };

    let files = match write_ibex_packages(&packages_root) {
        Ok(f) => f,
        Err(msg) => {
            if json_out {
                println!("{{\"ok\":false,\"error\":{}}}", json_quote(&msg));
            } else {
                eprintln!("ibex3c --ibx --init: {msg}");
            }
            return ExitCode::from(1);
        }
    };

    let mode = if use_node_modules {
        "node_modules"
    } else {
        "ibex_packages"
    };

    if json_out {
        let mut arr = String::from("[");
        for (idx, p) in files.iter().enumerate() {
            if idx > 0 {
                arr.push(',');
            }
            arr.push_str(&json_quote(&p.display().to_string()));
        }
        arr.push(']');
        println!(
            "{{\"ok\":true,\"dir\":{},\"packagesRoot\":{},\"mode\":{},\"fileCount\":{},\"files\":{arr}}}",
            json_quote(&target_dir.display().to_string()),
            json_quote(&packages_root.display().to_string()),
            json_quote(mode),
            files.len()
        );
        return ExitCode::SUCCESS;
    }

    println!(
        "ibex-ts init: wrote @ibex/prelude + @ibex/std ({} files) -> {}",
        files.len(),
        packages_root.join("@ibex").display()
    );
    if use_node_modules {
        println!(
            "  Ready: `tsc --noEmit` and `node --experimental-strip-types` resolve `@ibex/prelude` and `@ibex/std/*` directly."
        );
    } else {
        println!("  Detected package.json -> wrote package-manager-safe packages under `.ibex/packages/`.");
        println!("  Add to package.json \"dependencies\" (so `npm`/`pnpm`/`bun install` links them safely):");
        println!("    \"@ibex/prelude\": \"file:.ibex/packages/@ibex/prelude\",");
        println!("    \"@ibex/std\": \"file:.ibex/packages/@ibex/std\"");
        println!("  Or add to tsconfig.json \"compilerOptions.paths\":");
        println!("    \"@ibex/prelude\": [\"./.ibex/packages/@ibex/prelude/index.d.ts\"],");
        println!("    \"@ibex/std/*\": [\"./.ibex/packages/@ibex/std/*.d.ts\"]");
        println!("  (Pass `--node-modules` to write directly into `node_modules/@ibex/` instead.)");
    }
    ExitCode::SUCCESS
}

fn json_quote(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => {
                use std::fmt::Write as _;
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}
