//! Static value types of speculative regions and how they are held in C.

/// What a heap value is known to be, beyond its storage.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Hint {
    None,
    /// Equal to the cached value of path node `n` (invariant inside a region).
    Path(u32),
    /// Loaded from a property with this name (callee candidates by name).
    Key(u32),
    /// Invariant within the current C function: node `n` of its load cache.
    Inv(u32),
}

#[derive(Clone, PartialEq, Debug)]
pub(crate) enum Ty {
    /// Not reached yet.
    Bot,
    /// A number, held as a C `double`.
    Num,
    /// A boolean, held as a C `int`.
    Bool,
    Undef,
    Null,
    /// A module string constant, materialized only on demand.
    Str(u32),
    /// A NaN-boxed value that is never a region (arena) object.
    Heap(Hint),
    /// A region object of class `cls` whose fields in `present` are known to exist; the third
    /// field is the register this one is known to alias (`NO_GRP` if none).
    Arena(u32, u64, u16),
    /// A region object held in C locals (`L{site}_*`), never addressed: object of `site`,
    /// class `cls`, fields in `present` known to exist. Only one such object per site is live.
    Local(u32, u32, u64),
    /// Any NaN-boxed value, possibly a region object.
    Val,
    /// The arguments object of inline frame `k` (compile time only).
    Args(u32),
}

pub(crate) const NO_GRP: u16 = u16::MAX;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Store {
    None,
    D,
    B,
    V,
}

impl Ty {
    pub(crate) fn store(&self) -> Store {
        match self {
            Ty::Num => Store::D,
            Ty::Bool => Store::B,
            Ty::Heap(_) | Ty::Arena(..) | Ty::Val => Store::V,
            _ => Store::None,
        }
    }

    /// Least upper bound used at control-flow merges.
    pub(crate) fn join(&self, o: &Ty) -> Ty {
        use Ty::*;
        if self == o {
            return self.clone();
        }
        match (self, o) {
            (Bot, x) | (x, Bot) => x.clone(),
            (Args(_), _) | (_, Args(_)) => Val,
            (Arena(a, p, g), Arena(b, q, h)) if a == b => Arena(*a, p & q, if g == h { *g } else { NO_GRP }),
            (Local(s, c, p), Local(t, d, q)) if s == t && c == d => Local(*s, *c, p & q),
            (Local(..), _) | (_, Local(..)) => Val,
            (Heap(a), Heap(b)) => Heap(if a == b { *a } else { Hint::None }),
            (Arena(..) | Val, _) | (_, Arena(..) | Val) => Val,
            _ => Heap(Hint::None),
        }
    }

    pub(crate) fn may_be_arena(&self) -> bool {
        matches!(self, Ty::Arena(..) | Ty::Val)
    }
}

/// C expression converting `e` of type `from` into the storage of `to`, if possible.
pub(crate) fn conv(e: &str, from: &Ty, to: &Ty) -> Option<String> {
    let fs = from.store();
    let ts = to.store();
    if ts == Store::None {
        return Some(String::new());
    }
    if fs == ts {
        return Some(e.to_string());
    }
    Some(match (from, ts) {
        (Ty::Num, Store::V) => format!("f64_to_u64({e})"),
        (Ty::Bool, Store::V) => format!("(ETAG_BOOL | (uint64_t)({e}))"),
        (Ty::Undef, Store::V) => "ETAG_UNDEFINED".into(),
        (Ty::Null, Store::V) => "ETAG_NULL".into(),
        (Ty::Bool, Store::D) => format!("((double)({e}))"),
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn joins_widen_to_storage_that_holds_both() {
        assert_eq!(Ty::Num.join(&Ty::Num), Ty::Num);
        assert_eq!(Ty::Arena(1, 0b11, 2).join(&Ty::Arena(1, 0b10, 2)), Ty::Arena(1, 0b10, 2));
        assert_eq!(Ty::Arena(1, 0, 2).join(&Ty::Arena(1, 0, 3)), Ty::Arena(1, 0, NO_GRP));
        assert_eq!(Ty::Arena(1, 0, NO_GRP).join(&Ty::Arena(2, 0, NO_GRP)), Ty::Val);
        assert_eq!(Ty::Num.join(&Ty::Undef), Ty::Heap(Hint::None));
        assert_eq!(Ty::Heap(Hint::Path(3)).join(&Ty::Heap(Hint::Path(4))), Ty::Heap(Hint::None));
        assert_eq!(Ty::Arena(1, 0, NO_GRP).join(&Ty::Null), Ty::Val);
        assert!(conv("x", &Ty::Arena(1, 0, NO_GRP), &Ty::Num).is_none());
    }
}
