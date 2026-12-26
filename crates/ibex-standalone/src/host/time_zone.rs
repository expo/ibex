//! @ref LLP 0019.003#3-built-in-identity-and-discovery — resolve time zones
//! in the standalone host. Never mutate the OS environment to change a zone.
use ibex_vm::host::{HostTimeZone, TimeZone};
use jiff::{Timestamp, tz::TimeZone as Zone};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

/// A zone, with the offsets of recently used blocks of time that hold no transition.
/// @ref LLP 0019.003#3-built-in-identity-and-discovery — a remembered offset is never stale
/// Each entry packs a block number, an offset in seconds and a flag that it is set.
#[derive(Debug)]
struct Local(Zone, [AtomicU64; 16]);

/// About 18.6 hours, so a block number fits in 32 bits for any time a `Date` can hold.
const BLOCK_BITS: u32 = 26;
/// Keeps offsets west of Greenwich positive.
const OFFSET_BIAS: i32 = 1 << 20;

impl Local {
    fn new(zone: Zone) -> Self {
        Self(zone, [const { AtomicU64::new(0) }; 16])
    }

    fn find_offset(&self, utc_ms: i64) -> i32 {
        Timestamp::from_millisecond(utc_ms).map(|ts| self.0.to_offset(ts).seconds()).unwrap_or(0)
    }

    /// Whether the offset is the same for the whole block.
    fn steady(&self, block: i64) -> bool {
        let edge = |block: i64| Timestamp::from_millisecond(block << BLOCK_BITS);
        // A transition can fall exactly on the first instant, whose offset is already the new one.
        let (Ok(first), Ok(next)) = (edge(block), edge(block + 1)) else { return false };
        self.0.following(first).next().is_none_or(|change| change.timestamp() >= next)
    }
}

fn named(name: &str) -> Option<Zone> {
    if name.is_empty() || name.len() > 255 || name.split('/').any(|s| matches!(s, "" | "." | ".."))
    {
        return None;
    }
    Zone::get(name)
        .ok()
        .filter(|zone| zone.iana_name().is_some())
}

fn system_zone() -> Zone {
    // After 'delete process.env.TZ' the original OS variable may still exist.
    // Prefer the system's own link and never consult a user-provided path.
    #[cfg(unix)]
    if let Ok(link) = std::fs::read_link("/etc/localtime")
        && let Some((_, name)) = link.to_str().and_then(|s| s.rsplit_once("zoneinfo/"))
        && let Some(zone) = named(name)
    {
        return zone;
    }
    if std::env::var_os("TZ").is_none() {
        return Zone::system();
    }
    Zone::UTC
}

pub(super) fn update(vm: &mut ibex_vm::Vm, name: Option<&str>) {
    let zone = Arc::new(Local::new(match name {
        None => system_zone(),
        Some(s) => named(s.strip_prefix(':').unwrap_or(s)).unwrap_or(Zone::UTC),
    }));
    if let Some(shared) = &vm.host_env.time_zone {
        shared.replace(zone);
    } else {
        vm.host_env.time_zone = Some(HostTimeZone::new(zone));
    }
}

impl TimeZone for Local {
    fn name(&self) -> &str {
        match self.0.iana_name() {
            Some("Etc/UTC" | "Etc/GMT" | "GMT") | None => "UTC",
            Some(name) => name,
        }
    }

    fn offset_seconds(&self, utc_ms: i64) -> i32 {
        let block = utc_ms >> BLOCK_BITS;
        let entry = &self.1[block as usize % self.1.len()];
        let key = u64::from(block as u32) << 32 | 1 << 31;
        let known = entry.load(Relaxed);
        if known & (u64::MAX << 31) == key {
            return (known as u32 & 0x7fff_ffff) as i32 - OFFSET_BIAS;
        }
        let offset = self.find_offset(utc_ms);
        if i32::try_from(block).is_ok() && self.steady(block) {
            entry.store(key | (offset + OFFSET_BIAS) as u64, Relaxed);
        }
        offset
    }

    fn local_offset_seconds(&self, wall_ms: i64) -> i32 {
        let Ok(wall) = Timestamp::from_millisecond(wall_ms) else {
            return 0;
        };
        // Compatible disambiguation picks the earlier instant on a fold and
        // advances by the length of a gap, including non-hour transitions.
        let civil = Zone::UTC.to_datetime(wall);
        self.0
            .to_timestamp(civil)
            .map(|utc| ((wall_ms - utc.as_millisecond()) / 1000) as i32)
            .unwrap_or(0)
    }

    fn display_name(&self, utc_ms: i64) -> String {
        if self.name() == "UTC" {
            return "Coordinated Universal Time".into();
        }
        Timestamp::from_millisecond(utc_ms)
            .map(|ts| self.0.to_offset_info(ts).abbreviation().to_string())
            .unwrap_or_else(|_| "UTC".into())
    }

    fn lookup(&self, name: &str) -> Option<Arc<dyn TimeZone>> {
        Some(Arc::new(Local::new(named(name)?)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn remembered_offsets_match_the_zone_around_every_transition() {
        for name in ["America/New_York", "Australia/Lord_Howe", "Africa/Casablanca", "Asia/Kolkata", "Pacific/Apia", "UTC"] {
            let zone = Local::new(named(name).unwrap());
            let check = |ms: i64| assert_eq!(zone.offset_seconds(ms), zone.find_offset(ms), "{name} {ms}");
            let first = Timestamp::from_second(-3_000_000_000).unwrap();
            for change in zone.0.following(first).take(300) {
                let at = change.timestamp().as_millisecond();
                let block = (at >> BLOCK_BITS) << BLOCK_BITS;
                // Twice, so that the second read can use what the first one stored.
                for ms in [at - 1, at, block - 1, block, block + (1 << BLOCK_BITS), at + 1].repeat(2) {
                    check(ms);
                }
            }
            // Blocks 16 apart share an entry. The last times are outside the range of the zone rules.
            for ms in (-40..40).map(|i| i << (BLOCK_BITS + 4)).chain([-8_640_000_000_000_000, 8_640_000_000_000_000]) {
                check(ms);
                check(ms);
            }
        }
    }
}
