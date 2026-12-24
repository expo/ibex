//! Offline profiling of generated C, optionally including the prebuilt runtime helpers.
//! @ref LLP 0037.000#40 — train on one exact lowering before signing

use crate::{CompileAotOptions, configure_cc_common};
use sha2::{Digest, Sha256};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MachineProfile {
    /// An instrumented binary. Its caller chooses training inputs and LLVM_PROFILE_FILE.
    Generate,
    /// Clang's indexed profile, merged with llvm-profdata after training.
    Use(PathBuf),
}

#[path = "../../helper_profile.rs"]
mod helper_profile;

// @ref LLP 0037.000#191 — incompatible module summaries make LLVM
// abort inside the linker. Reject a mixed build before launching it.
pub(super) fn thin(profile: Option<&MachineProfile>, runtime: &Path) -> Result<bool, String> {
    // @ref LLP 0037.000#215 — two instrumenters in one executable
    // would share runtime symbols despite different LLVM versions.
    if matches!(profile, Some(MachineProfile::Generate)) {
        let bytes = std::fs::read(runtime).map_err(|e| format!("{}: {e}", runtime.display()))?;
        if stamped(&bytes, helper_profile::RUST_TRAIN) {
            return Err("train Clang and the Rust AOT runtime in separate builds".into());
        }
    }
    let arm = cfg!(all(target_arch = "aarch64", target_os = "macos"));
    match std::env::var("IBEX_AOT_THINLTO").as_deref() {
        Ok("1") => return Ok(arm && matches!(profile, Some(MachineProfile::Use(_)))),
        Ok("program") => {}
        _ => return Ok(false),
    }
    if !arm
        && !cfg!(all(
            target_arch = "x86_64",
            target_os = "linux",
            target_env = "gnu"
        ))
    {
        return Err("program ThinLTO requires arm64 macOS or x86-64 Linux with Clang".into());
    }
    let input = match profile {
        Some(MachineProfile::Use(path)) => Some(path.as_path()),
        Some(MachineProfile::Generate) => None,
        None => return Err("program ThinLTO requires offline training or a profile".into()),
    };
    let mark = helper_profile::stamp(input)?;
    let bytes = std::fs::read(runtime).map_err(|e| format!("{}: {e}", runtime.display()))?;
    if !stamped(&bytes, &mark) {
        return Err("rebuild the runtime with IBEX_AOT_HELPER_PROFILE=generate for training or with the same .profdata file for use".into());
    }
    Ok(input.is_some())
}

fn stamped(bytes: &[u8], mark: &str) -> bool {
    bytes.split_inclusive(|b| *b == 0).any(|s| {
        s.strip_suffix(&[0])
            .is_some_and(|data| data.ends_with(mark.as_bytes()))
    })
}

const PREFIX: &str = "ibex_aot_profile_";

impl MachineProfile {
    pub(super) fn resolved(&self) -> Result<Self, String> {
        match self {
            Self::Generate => Ok(Self::Generate),
            Self::Use(path) => path
                .canonicalize()
                .map(Self::Use)
                .map_err(|e| format!("{}: {e}", path.display())),
        }
    }

    pub(super) fn configure(&self, command: &mut Command, source: &Path, object: &Path) {
        // LLVM keys local functions by the spelling of the input filename.
        // A different temporary directory silently loses the profile for
        // the whole body behind each public entry trampoline.
        command
            .current_dir(source.parent().unwrap())
            .arg("-I.")
            .arg("-c")
            .arg(source.file_name().unwrap())
            .arg("-o")
            .arg(object.file_name().unwrap());
        match self {
            Self::Generate => {
                command.arg("-fprofile-generate");
            }
            Self::Use(path) => {
                let mut flag = std::ffi::OsString::from("-fprofile-use=");
                flag.push(path);
                command.arg(flag).arg("-Werror=profile-instr-out-of-date");
            }
        }
    }

    // LLVM matches functions independently. Two modules can have identically
    // numbered functions with the same CFG and completely different semantics.
    // Check the whole input first, including the shared helpers and shard order.
    pub(super) fn bind(
        &self,
        cc: &str,
        options: &CompileAotOptions,
        header: &str,
        files: &[(PathBuf, PathBuf)],
    ) -> Result<(), String> {
        let version = Command::new(cc)
            .arg("--version")
            .output()
            .map_err(|e| format!("cannot identify {cc}: {e}"))?;
        if !version.status.success() {
            return Err(format!("cannot identify {cc} for AOT profiling"));
        }
        let mut flags = Command::new(cc);
        configure_cc_common(&mut flags, options);
        let mut hash = Sha256::new();
        let mut add = |bytes: &[u8]| {
            hash.update((bytes.len() as u64).to_le_bytes());
            hash.update(bytes);
        };
        add(b"ibex-shard-basename-v1");
        add(&version.stdout);
        for arg in flags.get_args() {
            add(arg.as_encoded_bytes());
        }
        add(header.as_bytes());
        for (source, _) in files {
            add(source.file_name().unwrap().as_encoded_bytes());
            add(&std::fs::read(source).map_err(|e| format!("{}: {e}", source.display()))?);
        }
        let key = format!("{PREFIX}{:x}", hash.finalize());
        match self {
            Self::Generate => {
                // A retained definition gives the profile a build identity even
                // when all training inputs miss every native entry.
                let mut entry = std::fs::OpenOptions::new()
                    .append(true)
                    .open(&files[0].0)
                    .map_err(|e| format!("cannot open AOT entry: {e}"))?;
                // @ref LLP 0037.000#322 — ELF section GC can discard a compiler-used function.
                writeln!(
                    entry,
                    "\n#if defined(__ELF__) && defined(__has_attribute)\n\
                     #if __has_attribute(retain)\n\
                     __attribute__((retain))\n\
                     #endif\n\
                     #endif\n\
                     __attribute__((used)) void {key}(void) {{}}"
                )
                .map_err(|e| format!("cannot mark AOT profile: {e}"))
            }
            Self::Use(path) => check_identity(path, &key),
        }
    }
}

fn check_identity(path: &Path, expected: &str) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    let mut tool = {
        let mut cmd = Command::new("xcrun");
        cmd.arg("llvm-profdata");
        cmd
    };
    #[cfg(not(target_os = "macos"))]
    let mut tool = Command::new("llvm-profdata");
    let result = tool
        .arg("show")
        .arg(format!("--function={PREFIX}"))
        .arg(path)
        .output()
        .map_err(|e| format!("cannot run llvm-profdata: {e}"))?;
    if !result.status.success() {
        return Err(format!(
            "cannot read AOT profile: {}",
            String::from_utf8_lossy(&result.stderr)
        ));
    }
    if !matches_identity(&String::from_utf8_lossy(&result.stdout), expected) {
        return Err("AOT profile is unbound, mixed or stale. Retrain on the same source, feedback, selection and toolchain.".into());
    }
    Ok(())
}

fn matches_identity(report: &str, expected: &str) -> bool {
    report
        .lines()
        .filter_map(|line| line.trim().strip_suffix(':'))
        .filter(|name| name.starts_with(PREFIX))
        .eq([expected])
}

// @ref LLP 0037.000#121 — propose one more offline layout for an already
// profiled program. Preserve native order within the guest code. Leave
// the first image private and publish only the successful final link.
#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
pub(super) fn group_guest(
    linker: &mut Command,
    image: &Path,
    dir: &Path,
    prefix: &str,
) -> Result<(), String> {
    if std::env::var("IBEX_AOT_GROUP_GUEST").as_deref() != Ok("1") {
        return Ok(());
    }
    let symbols = Command::new("xcrun")
        .args(["nm", "-n"])
        .arg(image)
        .output()
        .map_err(|e| format!("cannot read guest symbols: {e}"))?;
    if !symbols.status.success() {
        return Err(format!(
            "cannot read guest symbols: {}",
            String::from_utf8_lossy(&symbols.stderr)
        ));
    }
    let list = guest_order(&String::from_utf8_lossy(&symbols.stdout), prefix);
    if list.is_empty() {
        return Ok(());
    }
    let order = dir.join("guest.order");
    std::fs::write(&order, list).map_err(|e| format!("cannot write guest order: {e}"))?;
    let result = linker
        .args(["-Xlinker", "-order_file", "-Xlinker"])
        .arg(order)
        .output()
        .map_err(|e| format!("cannot relink guest layout: {e}"))?;
    if !result.status.success() {
        return Err(format!(
            "guest layout link failed: {}",
            String::from_utf8_lossy(&result.stderr)
        ));
    }
    Ok(())
}

#[cfg(any(test, all(target_os = "macos", target_arch = "aarch64")))]
fn guest_order(text: &str, prefix: &str) -> String {
    let stem = format!("_{prefix}_fn_");
    let mut order = String::new();
    for line in text.lines() {
        let mut fields = line.split_whitespace();
        let (Some(address), Some("t" | "T"), Some(symbol), None) =
            (fields.next(), fields.next(), fields.next(), fields.next())
        else {
            continue;
        };
        if !address.bytes().all(|b| b.is_ascii_hexdigit()) {
            continue;
        }
        let Some(rest) = symbol.strip_prefix(&stem) else {
            continue;
        };
        let (id, part) = rest.split_once('_').unwrap_or((rest, ""));
        if !id.is_empty()
            && id.bytes().all(|b| b.is_ascii_digit())
            && matches!(part, "" | "run" | "reg")
            && !rest.ends_with('_')
        {
            order.push_str(symbol);
            order.push('\n');
        }
    }
    order
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layout_preserves_link_order_and_only_names_guest_text() {
        let text = "1000 t _m_fn_42_run\n1004 T _m_fn_42\n1008 t _m_fn_2_reg\n\
                    100c d _m_fn_9\n1010 t _other_fn_1\n1014 t _m_fn_1_extra\n\
                    1018 t _m_fn_4_\n101c t _m_fn_6 trailing\n U _m_fn_3\n";
        assert_eq!(
            guest_order(text, "m"),
            "_m_fn_42_run\n_m_fn_42\n_m_fn_2_reg\n"
        );
        assert!(guest_order(text, "empty").is_empty());
    }

    #[test]
    fn rejects_unbound_foreign_or_mixed_profiles() {
        let key = "ibex_aot_profile_abcd";
        let valid = "Counters:\n  ibex_aot_profile_abcd:\n    Hash: 0x1\n";
        assert!(matches_identity(valid, key));
        assert!(!matches_identity("Functions shown: 0", key));
        assert!(!matches_identity(valid, "ibex_aot_profile_abc"));
        assert!(!matches_identity(
            &format!("{valid}  ibex_aot_profile_other:\n"),
            key
        ));
    }

    // @ref LLP 0037.000#322 — check the section after profile instrumentation.
    #[test]
    #[ignore = "requires Clang with the AArch64 ELF target and retain attribute"]
    fn arm64_elf_keeps_the_profile_identity() {
        let dir = crate::create_unique_temp_dir(0).unwrap();
        let entry = dir.0.join("shard_entry.c");
        std::fs::write(&entry, "int main(void) { return 0; }").unwrap();
        MachineProfile::Generate
            .bind(
                "clang",
                &CompileAotOptions::default(),
                "",
                &[(entry.clone(), dir.0.join("shard_entry.o"))],
            )
            .unwrap();
        let out = Command::new("clang")
            .args([
                "--target=aarch64-linux-android26",
                "-O2",
                "-ffunction-sections",
                "-fprofile-generate",
                "-S",
                "-o",
                "-",
            ])
            .arg(entry)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        let asm = String::from_utf8(out.stdout).unwrap();
        let section = format!(".text.{PREFIX}");
        assert!(asm.lines().any(|line| {
            line.contains(&section)
                && line
                    .split('"')
                    .nth(1)
                    .is_some_and(|flags| flags.contains('R'))
        }));
    }

    #[test]
    fn requires_a_complete_helper_stamp_in_the_archive() {
        let mark = helper_profile::stamp(None).unwrap();
        let archive = format!("ar\0object{mark}\0other\0");
        assert!(stamped(archive.as_bytes(), &mark));
        assert!(!stamped(archive.as_bytes(), &mark[..mark.len() - 1]));
        assert!(!stamped(mark.as_bytes(), &mark));
        assert!(!stamped(b"other\0", &mark));
    }

    #[test]
    fn profile_path_is_one_argument_and_only_training_instruments() {
        let mut command = Command::new("clang");
        MachineProfile::Use("a b.profdata".into()).configure(
            &mut command,
            Path::new("random/shard_0.c"),
            Path::new("random/shard_0.o"),
        );
        let flags: Vec<_> = command.get_args().collect();
        assert_eq!(command.get_current_dir(), Some(Path::new("random")));
        assert_eq!(flags[2], "shard_0.c");
        assert!(flags.iter().any(|s| *s == "-fprofile-use=a b.profdata"));
        assert!(!flags.iter().any(|s| *s == "-fprofile-generate"));
    }
}
