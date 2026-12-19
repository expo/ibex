//! The abstract heap: one `Obj` per allocation site (and builtin object) with what each of its
//! properties can hold. Code that runs once, such as a script's top level, has a position in
//! time, and the properties of objects made there remember when they were assigned: a method
//! that is first called after a class was set up does not see the class half built.

use super::types::{NEVER, Ty, Types};
use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

/// Marks an object id in a type as the newest object of its site, not yet visible outside the
/// function that made it. Such an object is tracked exactly, in the function's own state.
pub(crate) const LOCAL: u32 = 1 << 31;

/// Positions of the calls that lead to an instruction executed once, outermost first.
pub(crate) type Time = Rc<[u32]>;

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Kind {
    Global,
    /// Builtin object or function, named by the path that leads to it.
    Native(String),
    Closure(u32),
    /// The object a function has as `prototype` from the start.
    Proto(u32),
    /// Instance made by `new` of this closure object.
    Inst(u32),
    Literal,
    Array,
    /// `arguments` or a rest array.
    Args,
    Cell,
}

#[derive(Clone, Debug)]
struct Entry {
    /// When it was assigned, or the earliest moment it could have been when not `exact`.
    time: Option<Time>,
    exact: bool,
    ty: Ty,
}

/// When code reads: not before `from`, and not after `to`.
#[derive(Clone, Debug, Default)]
pub(crate) struct When {
    pub(crate) from: Option<Time>,
    pub(crate) to: Option<Time>,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct Prop {
    entries: Vec<Entry>,
    /// `(t, c)`: from `t` on the property was certainly assigned, and what it held before `c`
    /// is gone.
    kills: Vec<(Time, Time)>,
    grown: u8,
    pub(crate) readers: BTreeSet<u32>,
}

fn before(a: &Time, b: &Time) -> bool {
    a[..].cmp(&b[..]) == Ordering::Less
}

impl Prop {
    /// What a read can find, and whether it can find nothing.
    pub(crate) fn read(&self, types: &mut Types, when: &When) -> (Ty, bool) {
        let cut = when.from.as_ref().and_then(|from| self.kills.iter().filter(|k| before(&k.0, from) || (k.0 == *from && before(&k.1, from))).map(|k| &k.1).max_by(|a, b| a[..].cmp(&b[..])));
        let mut ty = NEVER;
        for e in &self.entries {
            let late = matches!((&when.to, &e.time), (Some(to), Some(t)) if !before(t, to));
            let dead = e.exact && matches!((cut, &e.time), (Some(cut), Some(t)) if before(t, cut));
            if !late && !dead {
                ty = types.join(ty, e.ty);
            }
        }
        (ty, cut.is_none())
    }

    /// Everything it ever held.
    pub(crate) fn all(&self, types: &mut Types) -> Ty {
        self.entries.iter().fold(NEVER, |t, e| types.join(t, e.ty))
    }

    pub(crate) fn write(&mut self, types: &mut Types, time: Option<Time>, exact: bool, ty: Ty) -> bool {
        if ty == NEVER {
            return false;
        }
        let found = self.entries.iter_mut().find(|e| e.exact == exact && (!exact || e.time == time));
        let Some(e) = found else {
            self.entries.push(Entry { time, exact, ty });
            return true;
        };
        let mut changed = false;
        if !exact {
            let earlier = match (&e.time, &time) {
                (None, _) => false,
                (_, None) => true,
                (Some(old), Some(new)) => before(new, old),
            };
            if earlier {
                e.time = time;
                changed = true;
            }
        }
        let joined = if self.grown > 3 { types.widen(e.ty, ty) } else { types.join(e.ty, ty) };
        if joined != e.ty {
            e.ty = joined;
            self.grown = self.grown.saturating_add(1);
            changed = true;
        }
        changed
    }

    /// Its value when it was assigned exactly once, by code that runs once.
    /// Also from when on it has it.
    pub(crate) fn settled(&self) -> Option<(Ty, Time)> {
        // A branch can establish a binding before its join. Discard only writes
        // preceding the earliest assignment, not the assignment itself.
        let (last, cut) = self.kills.iter().max_by(|a, b| a.0[..].cmp(&b.0[..]))?;
        let mut live = self.entries.iter().filter(|e| !e.exact || e.time.as_ref().is_none_or(|t| !before(t, cut)));
        let e = live.next()?;
        (e.exact && live.next().is_none()).then(|| (e.ty, last.clone()))
    }

    pub(crate) fn assigned(&self) -> bool {
        !self.entries.is_empty()
    }

    /// Whether that is news.
    pub(crate) fn kill(&mut self, at: Time, cut: Time) -> bool {
        if self.kills.iter().any(|k| k.0 == at && k.1 == cut) {
            return false;
        }
        self.kills.retain(|k| k.0 != at);
        self.kills.push((at, cut));
        true
    }
}

#[derive(Clone, Debug)]
pub(crate) struct Obj {
    pub(crate) kind: Kind,
    /// Function and instruction that make it.
    pub(crate) site: (u32, usize),
    /// Only one object is ever made here.
    pub(crate) single: bool,
    pub(crate) proto: Ty,
    pub(crate) props: BTreeMap<u32, Prop>,
    /// Values stored under names the analysis does not know.
    pub(crate) any: Ty,
    /// Values at integer keys.
    pub(crate) elems: Ty,
    /// An `Args` object's values by position.
    pub(crate) tuple: Vec<Ty>,
    /// A closure's captured values.
    pub(crate) upvals: Vec<Ty>,
    /// A cell's value.
    pub(crate) cell: Prop,
    /// Fields every object of this site has when it becomes visible to other code, in the
    /// order it got them. `None` until the first one does.
    pub(crate) init: Option<Vec<u32>>,
    pub(crate) escaped: bool,
    /// Contexts to run again when the prototype, element or unknown-name types grow.
    pub(crate) readers: BTreeSet<u32>,
    grown: u8,
}

impl Obj {
    pub(crate) fn new(kind: Kind, site: (u32, usize), single: bool) -> Self {
        Self {
            kind,
            site,
            single,
            proto: NEVER,
            props: BTreeMap::new(),
            any: NEVER,
            elems: NEVER,
            tuple: Vec::new(),
            upvals: Vec::new(),
            cell: Prop::default(),
            init: None,
            escaped: false,
            readers: BTreeSet::new(),
            grown: 0,
        }
    }

    pub(crate) fn add_elems(&mut self, types: &mut Types, ty: Ty) -> bool {
        let new = if self.grown > 3 { types.widen(self.elems, ty) } else { types.join(self.elems, ty) };
        let changed = new != self.elems;
        if changed {
            self.elems = new;
            self.grown = self.grown.saturating_add(1);
        }
        changed
    }
}

/// An object only its maker can see: exact fields in the order they were added.
#[derive(Clone, Debug, PartialEq, Default)]
pub(crate) struct Local {
    pub(crate) fields: Vec<(u32, Ty)>,
    pub(crate) elems: Ty0,
    pub(crate) any: Ty0,
    pub(crate) tuple: Vec<Ty>,
    pub(crate) upvals: Vec<Ty>,
    pub(crate) cell: Ty0,
    /// Some path added fields this does not list; they are recorded in the heap.
    pub(crate) partial: bool,
}

/// `Ty` with the empty type as default.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Ty0(pub(crate) Ty);
impl Default for Ty0 {
    fn default() -> Self {
        Self(NEVER)
    }
}

impl Local {
    /// The object as either branch left it: fields both gave it, in their common order. The
    /// rest are returned and must be recorded as fields it may have.
    pub(crate) fn join(&self, types: &mut Types, o: &Local) -> (Local, Vec<(u32, Ty)>) {
        let n = self.fields.iter().zip(&o.fields).take_while(|(a, b)| a.0 == b.0).count();
        let fields = (0..n).map(|i| (self.fields[i].0, types.join(self.fields[i].1, o.fields[i].1))).collect();
        let rest: Vec<(u32, Ty)> = self.fields[n..].iter().chain(&o.fields[n..]).copied().collect();
        let partial = self.partial || o.partial || !rest.is_empty();
        let mut zip = |a: &[Ty], b: &[Ty]| -> Vec<Ty> {
            (0..a.len().max(b.len())).map(|i| types.join(a.get(i).copied().unwrap_or(NEVER), b.get(i).copied().unwrap_or(NEVER))).collect()
        };
        let (tuple, upvals) = (zip(&self.tuple, &o.tuple), zip(&self.upvals, &o.upvals));
        (
            Local {
                fields,
                elems: Ty0(types.join(self.elems.0, o.elems.0)),
                any: Ty0(types.join(self.any.0, o.any.0)),
                tuple,
                upvals,
                cell: Ty0(types.join(self.cell.0, o.cell.0)),
                partial,
            },
            rest,
        )
    }
}
