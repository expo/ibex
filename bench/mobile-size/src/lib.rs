//! A library that embeds Ibex as a phone app does, so that its size is Ibex's cost.
//! `scripts/mobile-size.sh` builds and measures it.
//!
//! The entry point keeps what an app reaches: bytecode loading, calls, template resets and
//! snapshots. The linker drops the rest, including `String.prototype.normalize`, which a host
//! installs only for apps that use it.

use ibex_seam::IbexHost;
use ibex_vm::VmConfig;
use ibex_vm::snapshot::{restore_snapshot, save_snapshot};

/// # Safety
/// `ibc` must point to `len` readable bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ibex_mobile_size(ibc: *const u8, len: usize) -> i32 {
    // SAFETY: the caller promises `len` readable bytes.
    let ibc = unsafe { std::slice::from_raw_parts(ibc, len) }.to_vec();
    match run(ibc) {
        Some(len) => len as i32,
        None => -1,
    }
}

fn run(ibc: Vec<u8>) -> Option<usize> {
    let mut host = IbexHost::from_ibc(ibc, VmConfig::default()).ok()?;
    let template = host.snapshot_template().ok()?;
    let answer = host.call_str("main", "x").ok()?;
    host.reset(&template).ok()?;
    let mut host = IbexHost::from_template(&template, VmConfig::default()).ok()?;
    let snapshot = save_snapshot(host.vm_mut()).ok()?;
    restore_snapshot(&snapshot, VmConfig::default()).ok()?;
    Some(answer.len())
}
