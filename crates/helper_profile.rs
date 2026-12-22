//! @ref LLP 0037.000#191 — the linker imports functions between shards
//! and helpers only when both were built with the same profile summary.
//! This is a build mismatch check, independent of code signing.
use std::path::Path;

// @ref LLP 0037.000#215 — this archive already has an LLVM profiler.
pub const RUST_TRAIN: &str = "ibex_rust_aot_instrumentation_v1";

pub fn stamp(profile: Option<&Path>) -> Result<String, String> {
    let bytes = profile
        .map(std::fs::read)
        .transpose()
        .map_err(|e| format!("reading helper profile {profile:?}: {e}"))?;
    Ok(identity(bytes.as_deref()))
}

fn identity(input: Option<&[u8]>) -> String {
    let Some(bytes) = input else {
        return "ibex-helper-profile-v1-generate".to_owned();
    };
    // Use the same FNV-1a checksum as the bytecode build identity.
    let hash = bytes.iter().fold(0xcbf2_9ce4_8422_2325u64, |h, &b| {
        (h ^ u64::from(b)).wrapping_mul(0x0000_0100_0000_01b3)
    });
    format!("ibex-helper-profile-v1-{:x}-{hash:016x}", bytes.len())
}

#[cfg(test)]
#[test]
fn distinguishes_phase_and_profile_contents() {
    assert_ne!(identity(None), identity(Some(b"")));
    assert_ne!(identity(Some(b"abc")), identity(Some(b"abd")));
    assert_eq!(
        identity(Some(b"abc")),
        "ibex-helper-profile-v1-3-e71fa2190541574b"
    );
}
