//! @ref LLP 0037.000.000#3 — record outcomes at the outer edge once.
//! Feedback can only remove a candidate. It cannot discharge a guard.
use super::*;

pub(super) enum Policy {
    All,
    Train,
    Select(BTreeSet<(u32, usize)>),
}

impl Policy {
    pub(super) fn load(key: &str, hash: u64) -> Result<Self, String> {
        let Some(path) = std::env::var_os(key) else {
            return Ok(Self::All);
        };
        if path == "train" {
            return Ok(Self::Train);
        }
        let rows = std::fs::read_to_string(&path)
            .map_err(|e| format!("reading edge profile {path:?}: {e}"))?;
        Self::parse(&rows, hash).ok_or("invalid or stale edge profile".into())
    }

    fn parse(rows: &str, hash: u64) -> Option<Self> {
        let mut selected = BTreeSet::new();
        let mut seen = BTreeSet::new();
        for row in rows.lines().filter_map(|l| l.strip_prefix("ibex-edge ")) {
            let mut cells = row.split_whitespace();
            if u64::from_str_radix(cells.next()?, 16).ok()? != hash {
                return None;
            }
            let key = (cells.next()?.parse().ok()?, cells.next()?.parse().ok()?);
            let success = cells.next()?.parse::<u64>().ok()?;
            let retry = cells.next()?.parse::<u64>().ok()?;
            let resume = cells.next()?.parse::<u64>().ok()?;
            if cells.next().is_some() || !seen.insert(key) {
                return None;
            }
            // Publishing frames and finishing in bytecode costs much
            // more than declining before a write. Bias toward precision.
            let failures = u128::from(retry) + 32 * u128::from(resume);
            if success >= 1000 && u128::from(success) >= 16 * failures {
                selected.insert(key);
            }
        }
        Some(Self::Select(selected))
    }

    pub(super) fn observe(
        &self,
        helpers: &mut String,
        name: &str,
        hash: u64,
        id: u32,
        pc: usize,
    ) -> Option<String> {
        match self {
            Self::All => Some(String::new()),
            Self::Select(sites) => sites.contains(&(id, pc)).then(String::new),
            Self::Train => {
                writeln!(
                    helpers,
                    r#"
#include <stdio.h>
static unsigned long long {name}_count[3];
__attribute__((destructor)) static void {name}_save(void) {{
    fprintf(stderr,"ibex-edge {hash:016x} {id} {pc} %llu %llu %llu\n",
        {name}_count[1],{name}_count[0],{name}_count[2]);
}}"#
                )
                .unwrap();
                Some(format!(
                    "__atomic_fetch_add(&{name}_count[_path_status>1?2:_path_status],1,__ATOMIC_RELAXED);"
                ))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn bounded_selection() {
        let text = "ibex-edge cf 7 12 1024 32 1\nibex-edge cf 7 20 1024 33 1\nibex-edge cf 9 1 999 0 0\nibex-edge cf 7 21 5000 0 18446744073709551615";
        let Some(Policy::Select(s)) = Policy::parse(text, 207) else {
            panic!()
        };
        assert_eq!(s, BTreeSet::from([(7, 12)]));
        assert!(Policy::parse(text, 206).is_none());
        assert!(Policy::parse(&format!("{text}\n{text}"), 207).is_none());
        assert!(Policy::parse("ibex-edge cf 7 12 123", 207).is_none());
    }
}
