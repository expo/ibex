//! The fixpoint: every function is interpreted over types, once per distinct receiver object
//! and, for code that runs once, per call site, until no property, argument or result grows.
//!
//! The result holds for any execution of the program, whichever tier runs it, because it
//! follows from the bytecode alone. What the analysis cannot follow (an accessor, a value
//! handed to an unmodelled builtin) either widens types to "anything" or ends it with `Err`.

use super::cfg::Cfg;
use super::heap::*;
use super::natives;
use super::plan::{Event, Missing};
use super::state::{State, rename};
use super::types::*;
use crate::analyze::{DecodedOp, FuncAnalysis};
use ibex_bc::{FUNC_FLAG_ASYNC, FUNC_FLAG_GENERATOR, FUNC_FLAG_NO_PROTOTYPE, ModuleView};
use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};
use std::rc::Rc;

pub(crate) struct Func {
    pub(crate) fa: FuncAnalysis,
    pub(crate) cfg: Cfg,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Exit {
    /// No return seen yet.
    Never,
    /// The receiver became visible to other code.
    Shared,
    Local(Local),
}

pub(crate) struct Ctx {
    pub(crate) fn_id: u32,
    pub(crate) clos: u32,
    pub(crate) this: Ty,
    /// Arguments by position; past the declared ones for functions that use `arguments`.
    pub(crate) args: Vec<Ty>,
    /// Join of the arguments past `args`.
    pub(crate) extra: Ty,
    pub(crate) entry: Option<Local>,
    pub(crate) once: Option<Time>,
    /// Earliest call, when every call has a position in time.
    pub(crate) first: Option<Time>,
    called: bool,
    pub(crate) ret: Ty,
    exit: Exit,
    must: BTreeMap<(u32, u32), Time>,
    callers: BTreeSet<u32>,
    pub(crate) blocks: Vec<Option<State>>,
    ret_escapes: bool,
    active: bool,
}

impl Ctx {
    /// Fields a receiver that stayed local has when the function returns.
    pub(crate) fn left(&self) -> Option<Vec<u32>> {
        if let Exit::Local(l) = &self.exit { Some(l.fields.iter().map(|f| f.0).collect()) } else { None }
    }
}

/// Arguments of a call; `rest` joins an unknown number of further ones.
#[derive(Clone, Debug, Default)]
pub(crate) struct Args {
    pub(crate) list: Vec<Ty>,
    pub(crate) rest: Option<Ty>,
}

pub(crate) struct Solver<'a> {
    pub(crate) view: &'a ModuleView<'a>,
    pub(crate) funcs: Rc<Vec<Func>>,
    pub(crate) types: Types,
    pub(crate) objs: Vec<Obj>,
    sites: HashMap<(u32, usize, u32, Option<Time>, u32), u32>,
    natives: HashMap<String, u32>,
    /// Constructor -> number of places that use it.
    places: HashMap<u32, usize>,
    names: Vec<Vec<u8>>,
    name_ids: HashMap<Vec<u8>, u32>,
    sids: Vec<u32>,
    pub(crate) ctxs: Vec<Ctx>,
    ctx_ids: HashMap<(u32, u32, Option<Time>), u32>,
    queue: VecDeque<u32>,
    queued: BTreeSet<u32>,
    depth: usize,
    /// Every value a `throw` statement throws.
    pub(crate) thrown: Ty,
    thrown_readers: BTreeSet<u32>,
    /// Names some `delete` removes.
    pub(crate) deleted: BTreeSet<u32>,
    pub(crate) fail: Option<String>,
    steps: usize,
    /// Collects calls while `Plan::record` replays a context.
    pub(crate) trace: Option<Vec<Event>>,
    pub(crate) any: Ty,
    pub(crate) undef: Ty,
}

const NONE: u32 = u32::MAX;
const MAX_PLACES: usize = 24;
const MAX_CTXS: usize = 20_000;
const MAX_STEPS: usize = 40_000;

impl<'a> Solver<'a> {
    pub(crate) fn run(view: &'a ModuleView<'a>) -> Result<Self, String> {
        let mut funcs = Vec::new();
        for id in 0..view.header.num_functions {
            let fa = crate::analyze::analyze_function(view, id)?;
            if fa.meta.flags & (FUNC_FLAG_ASYNC | FUNC_FLAG_GENERATOR) != 0 {
                return Err("generator or async function".into());
            }
            let cfg = Cfg::new(&fa);
            funcs.push(Func { fa, cfg });
        }
        let mut types = Types::new();
        let (any, undef) = (types.bits(ANY), types.bits(UNDEF));
        let mut s = Self {
            view,
            funcs: Rc::new(funcs),
            types,
            objs: vec![Obj::new(Kind::Global, (NONE, 0), true)],
            sites: HashMap::new(),
            natives: HashMap::new(),
            places: HashMap::new(),
            names: Vec::new(),
            name_ids: HashMap::new(),
            sids: Vec::new(),
            ctxs: Vec::new(),
            ctx_ids: HashMap::new(),
            queue: VecDeque::new(),
            queued: BTreeSet::new(),
            depth: 0,
            thrown: NEVER,
            thrown_readers: BTreeSet::new(),
            deleted: BTreeSet::new(),
            fail: None,
            steps: 0,
            trace: None,
            any,
            undef,
        };
        for sid in 0..view.header.num_strings {
            // The atom bridge consumes UTF-8. Bytecode strings are Latin-1
            // or UTF-16LE. Leave lone surrogates to the ordinary AOT loader.
            let e = view.string_entry(sid).ok_or("missing string")?;
            let id = if e.is_two_byte {
                let units: Vec<_> = e.raw.as_chunks::<2>().0.iter().copied().map(u16::from_le_bytes).collect();
                let text = String::from_utf16(&units).map_err(|_| "unpaired surrogate")?;
                s.intern(text.as_bytes())
            } else if e.raw.is_ascii() {
                s.intern(e.raw)
            } else {
                let text: String = e.raw.iter().copied().map(char::from).collect();
                s.intern(text.as_bytes())
            };
            s.sids.push(id);
        }
        let funcs = s.funcs.clone();
        for f in funcs.iter() {
            for i in &f.fa.insts {
                if let DecodedOp::DeleteById { atom, .. } = i.op {
                    s.deleted.insert(s.sids[usize::from(atom)]);
                }
            }
        }
        let op = s.native("Object.prototype");
        s.objs[0].proto = s.types.obj(op);
        let entry = view.header.entry_func;
        let clos = s.closure(entry, NONE, 0, Some(Rc::from([])), &[]);
        let this = s.types.obj(0);
        let id = s.context(clos, this, Some(Rc::from([])))?;
        s.enqueue(id);
        while let Some(id) = s.queue.pop_front() {
            s.queued.remove(&id);
            s.step(id);
            if let Some(e) = s.fail.take() {
                return Err(e);
            }
        }
        Ok(s)
    }

    pub(crate) fn intern(&mut self, n: &[u8]) -> u32 {
        if let Some(&i) = self.name_ids.get(n) {
            return i;
        }
        self.names.push(n.to_vec());
        let i = self.names.len() as u32 - 1;
        self.name_ids.insert(n.to_vec(), i);
        i
    }

    pub(crate) fn name(&self, n: u32) -> &str {
        std::str::from_utf8(&self.names[n as usize]).unwrap_or("?")
    }

    pub(crate) fn sid(&self, sid: u32) -> u32 {
        self.sids[sid as usize]
    }

    pub(crate) fn give_up(&mut self, why: &str) {
        self.fail.get_or_insert_with(|| why.to_owned());
    }

    pub(super) fn note(&mut self, e: Event) {
        if let Some(t) = &mut self.trace {
            t.push(e);
        }
    }

    fn enqueue(&mut self, id: u32) {
        if self.queued.insert(id) {
            self.queue.push_back(id);
        }
    }

    pub(super) fn failed(&self) -> bool {
        self.fail.is_some()
    }

    pub(super) fn wake_obj(&mut self, o: u32) {
        let r = self.objs[o as usize].readers.clone();
        self.wake(r);
    }

    pub(super) fn wake_all(&mut self) {
        for c in 0..self.ctxs.len() as u32 {
            self.enqueue(c);
        }
    }

    pub(super) fn kill(&mut self, o: u32, n: u32, at: Time, cut: Time) {
        let p = self.objs[o as usize].props.entry(n).or_default();
        if p.kill(at, cut) {
            let r = p.readers.clone();
            self.wake(r);
        }
    }

    fn wake(&mut self, readers: BTreeSet<u32>) {
        for r in readers {
            self.enqueue(r);
        }
    }

    fn step(&mut self, id: u32) {
        self.steps += 1;
        if self.steps > MAX_STEPS || self.ctxs.len() > MAX_CTXS {
            return self.give_up("too large");
        }
        if self.ctxs[id as usize].active {
            // It is being interpreted further up; it must look again once that is done.
            return self.enqueue(id);
        }
        self.ctxs[id as usize].active = true;
        self.depth += 1;
        self.interpret(id);
        self.depth -= 1;
        self.ctxs[id as usize].active = false;
    }

    // ---- objects -------------------------------------------------------------------------

    pub(crate) fn native(&mut self, path: &str) -> u32 {
        if let Some(&o) = self.natives.get(path) {
            return o;
        }
        let id = self.objs.len() as u32;
        self.objs.push(Obj::new(Kind::Native(path.to_owned()), (NONE, 0), true));
        self.natives.insert(path.to_owned(), id);
        if let Some(parent) = natives::proto_of(path) {
            let p = self.native(parent);
            self.objs[id as usize].proto = self.types.obj(p);
        }
        id
    }

    /// The object made at one place: by function `f` at `pc` for `owner`, the object whose
    /// constructor runs there, or for one call path of code that runs once.
    pub(crate) fn site(&mut self, kind: Kind, f: u32, pc: usize, owner: u32, once: Option<Time>, proto: &str) -> u32 {
        let extra = if let Kind::Inst(c) = kind { c } else { NONE };
        let mut key = (f, pc, owner, once, extra);
        if let Some(&o) = self.sites.get(&key) {
            return o;
        }
        if extra != NONE {
            // A constructor used all over the program is a plain record, not a container whose
            // uses differ: one object stands for what the remaining places make.
            let n = self.places.entry(extra).or_default();
            *n += 1;
            if *n > MAX_PLACES {
                key = (NONE, 0, NONE, None, extra);
                if let Some(&o) = self.sites.get(&key) {
                    return o;
                }
            }
        }
        let mut o = Obj::new(kind, (f, pc), key.3.is_some());
        if !proto.is_empty() {
            let p = self.native(proto);
            o.proto = self.types.obj(p);
        }
        let id = self.objs.len() as u32;
        self.objs.push(o);
        self.sites.insert(key, id);
        id
    }

    pub(crate) fn closure(&mut self, fn_id: u32, f: u32, pc: usize, once: Option<Time>, upvals: &[Ty]) -> u32 {
        let id = self.site(Kind::Closure(fn_id), f, pc, NONE, once.clone(), "Function.prototype");
        if self.objs[id as usize].upvals.len() < upvals.len() {
            self.objs[id as usize].upvals.resize(upvals.len(), NEVER);
        }
        let flags = self.funcs[fn_id as usize].fa.meta.flags;
        if flags & FUNC_FLAG_NO_PROTOTYPE == 0 && self.objs[id as usize].init.is_none() {
            let p = self.site(Kind::Proto(id), f, pc + (1 << 24), NONE, once.clone(), "Object.prototype");
            let (pt, ct) = (self.types.obj(p), self.types.obj(id));
            let (proto, ctor) = (self.intern(b"prototype"), self.intern(b"constructor"));
            for (o, n, t) in [(id, proto, pt), (p, ctor, ct)] {
                let p = self.objs[o as usize].props.entry(n).or_default();
                p.write(&mut self.types, once.clone(), once.is_some(), t);
                if let Some(t) = &once {
                    p.kill(t.clone(), t.clone());
                }
                self.objs[o as usize].init = Some(vec![n]);
            }
        }
        id
    }

    // ---- reading -------------------------------------------------------------------------


    /// What property `n` of object `o` itself holds, and whether it may be missing.
    pub(crate) fn own(&mut self, at: &At, st: &State, o: u32, n: u32) -> (Ty, bool) {
        let mut optional = true;
        if o & LOCAL != 0 {
            let l = &st.locals[&(o & !LOCAL)];
            if let Some(f) = l.fields.iter().find(|f| f.0 == n) {
                return (f.1, false);
            }
            if !l.partial {
                return (l.any.0, true);
            }
        }
        let id = (o & !LOCAL) as usize;
        if self.objs[id].escaped {
            return (self.any, true);
        }
        let when = at.when();
        let obj = &mut self.objs[id];
        obj.readers.insert(at.cx);
        let any = obj.any;
        if o & LOCAL == 0 && obj.init.as_ref().is_some_and(|i| i.contains(&n)) {
            optional = false;
        }
        let p = obj.props.entry(n).or_default();
        p.readers.insert(at.cx);
        let (t, absent) = p.read(&mut self.types, &when);
        let optional = (optional && absent) || self.deleted.contains(&n);
        (self.types.join(t, any), optional)
    }

    /// What reading property `n` of object `o` finds, on it or its prototypes.
    pub(crate) fn get(&mut self, at: &At, st: &State, o: u32, n: u32, hops: usize) -> Ty {
        if self.objs[(o & !LOCAL) as usize].kind == Kind::Array && self.name(n) == "length" {
            return self.types.int(0, u32::MAX.into());
        }
        let (t, absent) = self.own(at, st, o, n);
        if !absent {
            return t;
        }
        if hops > 16 {
            return self.any;
        }
        let id = (o & !LOCAL) as usize;
        let kind = self.objs[id].kind.clone();
        let builtin = match &kind {
            Kind::Global => natives::global(self, n),
            Kind::Native(path) => natives::member(self, path, n),
            Kind::Args if self.name(n) == "length" => Some(self.types.int(0, u32::MAX.into())),
            Kind::Closure(_) if matches!(self.name(n), "length") => Some(self.types.int(0, 255)),
            Kind::Closure(_) if matches!(self.name(n), "name") => Some(self.types.bits(STR)),
            _ => None,
        };
        let mut t = t;
        if matches!(&kind, Kind::Native(p) if p != "?" && !p.ends_with(".prototype"))
            && let Some(&some) = self.natives.get("?")
        {
            self.objs[some as usize].readers.insert(at.cx);
            t = self.types.join(t, self.objs[some as usize].any);
            let x = self.objs[some as usize].props.get(&n).map_or(NEVER, |p| p.all(&mut self.types));
            t = self.types.join(t, x);
        }
        if let Some(b) = builtin {
            return self.types.join(t, b);
        }
        let protos = self.types.get(self.objs[id].proto).clone();
        let mut r = t;
        for &p in &protos.objs {
            let x = self.get(at, st, p, n, hops + 1);
            r = self.types.join(r, x);
        }
        if protos.objs.is_empty() || protos.bits & NULL != 0 {
            r = self.types.join(r, self.undef);
        }
        if protos.bits & UNK != 0 {
            r = self.any;
        }
        r
    }

    /// `v.n` for any value.
    /// Whether a value of this type can be a function at all.
    pub(super) fn callable(&self, t: Ty) -> bool {
        let t = self.types.get(t);
        t.bits & UNK != 0 || t.objs.iter().any(|&o| matches!(self.objs[(o & !LOCAL) as usize].kind, Kind::Closure(_) | Kind::Native(_)))
    }

    pub(crate) fn get_of(&mut self, at: &At, st: &State, v: Ty, n: u32) -> Ty {
        let t = self.types.get(v).clone();
        if t.bits & UNK != 0 {
            return self.any;
        }
        let mut r = NEVER;
        for &o in &t.objs {
            let x = self.get(at, st, o, n, 0);
            if self.trace.is_some() && !self.callable(x) {
                self.note(Event::Throws(Missing::Class));
            }
            r = self.types.join(r, x);
        }
        for (bits, path) in [(STR, "String.prototype"), (NUM, "Number.prototype"), (BOOL, "Boolean.prototype"), (SYM | BIG, "Symbol.prototype")] {
            if t.bits & bits == 0 {
                continue;
            }
            let x = if bits == STR && self.name(n) == "length" {
                self.types.int(0, 1 << 30)
            } else {
                let p = self.native(path);
                self.get(at, st, p, n, 0)
            };
            r = self.types.join(r, x);
        }
        r
    }

    /// `v[k]` for integer keys.
    pub(crate) fn get_elem(&mut self, at: &At, st: &State, v: Ty) -> Ty {
        let t = self.types.get(v).clone();
        if t.bits & UNK != 0 {
            return self.any;
        }
        let gone = self.types.mark_rare(self.undef, UNDEF);
        let mut r = NEVER;
        for &o in &t.objs {
            let obj = &mut self.objs[(o & !LOCAL) as usize];
            obj.readers.insert(at.cx);
            let x = if obj.escaped || matches!(obj.kind, Kind::Native(_)) {
                self.any
            } else {
                let mut x = self.types.join(obj.elems, obj.any);
                for y in obj.tuple.clone() {
                    x = self.types.join(x, y);
                }
                if o & LOCAL != 0 {
                    let l = &st.locals[&(o & !LOCAL)];
                    x = self.types.join(x, l.elems.0);
                    x = self.types.join(x, l.any.0);
                    for &y in &l.tuple {
                        x = self.types.join(x, y);
                    }
                }
                x
            };
            r = self.types.join(r, x);
            r = self.types.join(r, gone);
        }
        if t.bits & STR != 0 {
            let x = self.types.bits(STR);
            r = self.types.join(r, x);
            r = self.types.join(r, gone);
        }
        if t.bits & (PRIM & !STR & !NULLISH) != 0 {
            r = self.types.join(r, self.undef);
        }
        r
    }

    /// Everything readable through a name the analysis does not know.
    pub(crate) fn get_unknown(&mut self, at: &At, st: &State, v: Ty) -> Ty {
        let t = self.types.get(v).clone();
        let mut r = self.get_elem(at, st, v);
        for &o in &t.objs {
            let mut chain = vec![o];
            while let Some(o) = chain.pop() {
                if chain.len() > 64 || matches!(self.objs[(o & !LOCAL) as usize].kind, Kind::Global) {
                    return self.any;
                }
                if matches!(self.objs[(o & !LOCAL) as usize].kind, Kind::Native(_)) {
                    let names: Vec<u32> = self.objs[(o & !LOCAL) as usize].props.keys().copied().collect();
                    for n in names {
                        let x = self.own(at, st, o, n).0;
                        r = self.types.join(r, x);
                    }
                    // The builtin members are functions; one object stands for all of them.
                    let some = self.native("?");
                    let some = self.types.obj(some);
                    r = self.types.join(r, some);
                    continue;
                }
                let mut names: Vec<u32> = self.objs[(o & !LOCAL) as usize].props.keys().copied().collect();
                if let Some(l) = st.locals.get(&(o & !LOCAL)).filter(|_| o & LOCAL != 0) {
                    names.extend(l.fields.iter().map(|f| f.0));
                }
                for n in names {
                    let x = self.own(at, st, o, n).0;
                    r = self.types.join(r, x);
                }
                let proto = self.types.get(self.objs[(o & !LOCAL) as usize].proto).objs.clone();
                self.objs[(o & !LOCAL) as usize].readers.insert(at.cx);
                chain.extend(proto);
            }
        }
        self.types.join(r, self.undef)
    }

    // ---- writing -------------------------------------------------------------------------

    /// Make every local object `v` refers to visible to other code; `v` with shared ids.
    pub(crate) fn publish(&mut self, at: &At, st: &mut State, v: Ty) -> Ty {
        let mut v = v;
        loop {
            let ids = State::locals_in(&self.types, v);
            let Some(&o) = ids.first() else { return v };
            self.publish_obj(at, st, o);
            v = rename(&mut self.types, v, o | LOCAL, o);
        }
    }

    pub(crate) fn publish_obj(&mut self, at: &At, st: &mut State, o: u32) {
        let Some(mut l) = st.locals.remove(&o) else { return };
        st.rename(&mut self.types, o | LOCAL, o);
        let fix = |s: &mut Self, st: &mut State, t: Ty| {
            let t = rename(&mut s.types, t, o | LOCAL, o);
            s.publish(at, st, t)
        };
        for f in &mut l.fields {
            f.1 = fix(self, st, f.1);
        }
        for t in l.tuple.iter_mut().chain(&mut l.upvals) {
            *t = fix(self, st, *t);
        }
        for t in [&mut l.elems, &mut l.any, &mut l.cell] {
            t.0 = fix(self, st, t.0);
        }
        let names: Vec<u32> = l.fields.iter().map(|f| f.0).collect();
        let obj = &mut self.objs[o as usize];
        let init = match &obj.init {
            None => names,
            Some(old) => old.iter().zip(&names).take_while(|(a, b)| a == b).map(|(a, _)| *a).collect(),
        };
        let mut woken = obj.init.as_ref() != Some(&init);
        obj.init = Some(init);
        woken |= obj.add_elems(&mut self.types, l.elems.0);
        let any = self.types.join(obj.any, l.any.0);
        woken |= std::mem::replace(&mut obj.any, any) != any;
        for (list, new) in [(&mut obj.tuple, &l.tuple), (&mut obj.upvals, &l.upvals)] {
            if list.len() < new.len() {
                list.resize(new.len(), NEVER);
            }
            for (a, &b) in list.iter_mut().zip(new) {
                let j = self.types.join(*a, b);
                woken |= std::mem::replace(a, j) != j;
            }
        }
        if obj.kind == Kind::Cell && l.cell.0 != NEVER {
            let (time, exact) = (at.time.clone(), at.exact);
            let obj = &mut self.objs[o as usize];
            woken |= obj.cell.write(&mut self.types, time.clone(), exact, l.cell.0);
            if let (Some(t), true, true) = (time, exact, at.certain) {
                woken |= obj.cell.kill(t.clone(), t);
            }
        }
        let escaped = self.objs[o as usize].escaped;
        if woken {
            let r = self.objs[o as usize].readers.clone();
            self.wake(r);
        }
        for (n, t) in l.fields {
            self.store(at, st, o, n, t, true);
        }
        if escaped {
            for t in [l.elems.0, l.any.0].into_iter().chain(l.tuple) {
                self.escape(at, st, t);
            }
        }
    }


    /// Record that shared object `o` gets `v` (already shared) as property `n`.
    pub(crate) fn store(&mut self, at: &At, st: &mut State, o: u32, n: u32, v: Ty, sole: bool) {
        let (time, exact) = (at.time.clone(), at.exact);
        let obj = &mut self.objs[o as usize];
        let (single, escaped) = (obj.single, obj.escaped);
        let p = obj.props.entry(n).or_default();
        let mut changed = p.write(&mut self.types, time.clone(), exact, v);
        if let (true, true, true, Some(t)) = (single, exact, sole, time) {
            if at.certain {
                changed |= p.kill(t.clone(), t);
            } else {
                st.must.insert((o, n), t);
            }
        }
        if changed {
            let r = p.readers.clone();
            self.wake(r);
        }
        if escaped {
            self.escape(at, st, v);
        }
    }

    /// `v.n = x`.
    pub(crate) fn put(&mut self, at: &At, st: &mut State, v: Ty, n: u32, x: Ty) {
        if self.name(n) == "__proto__" {
            return self.give_up("__proto__ assigned");
        }
        let t = self.types.get(v).clone();
        let sole = t.objs.len() == 1 && t.bits & !NULLISH == 0;
        if let (true, [o]) = (sole, &t.objs[..])
            && o & LOCAL != 0
        {
            let l = st.locals.get_mut(&(o & !LOCAL)).expect("local object");
            match l.fields.iter_mut().find(|f| f.0 == n) {
                Some(f) => f.1 = x,
                None if !l.partial => l.fields.push((n, x)),
                None => {
                    let x = self.publish(at, st, x);
                    if st.locals.contains_key(&(o & !LOCAL)) {
                        self.store(at, st, o & !LOCAL, n, x, false);
                    }
                }
            }
            return;
        }
        let v = self.publish(at, st, v);
        let x = self.publish(at, st, x);
        for o in self.types.get(v).objs.clone() {
            self.store(at, st, o, n, x, sole);
        }
        if t.bits & UNK != 0 {
            self.escape(at, st, x);
        }
    }

    /// `v[i] = x` for an integer `i`.
    pub(crate) fn put_elem(&mut self, at: &At, st: &mut State, v: Ty, x: Ty) {
        let t = self.types.get(v).clone();
        if let ([o], true) = (&t.objs[..], t.bits & !NULLISH == 0)
            && o & LOCAL != 0
        {
            let l = st.locals.get_mut(&(o & !LOCAL)).expect("local object");
            l.elems = Ty0(self.types.widen(l.elems.0, x));
            return;
        }
        let v = self.publish(at, st, v);
        let x = self.publish(at, st, x);
        for o in self.types.get(v).objs.clone() {
            let obj = &mut self.objs[o as usize];
            if obj.add_elems(&mut self.types, x) {
                let r = obj.readers.clone();
                self.wake(r);
            }
            if self.objs[o as usize].escaped {
                self.escape(at, st, x);
            }
        }
        if t.bits & UNK != 0 {
            self.escape(at, st, x);
        }
    }

    /// `v[k] = x` for a name `k` the analysis does not know.
    pub(crate) fn put_unknown(&mut self, at: &At, st: &mut State, v: Ty, x: Ty) {
        let v = self.publish(at, st, v);
        let x = self.publish(at, st, x);
        self.put_elem(at, st, v, x);
        for o in self.types.get(v).objs.clone() {
            // A store through "some builtin function" may be to any of them; `get` looks there.
            if matches!(&self.objs[o as usize].kind, Kind::Global | Kind::Native(_)) && Some(&o) != self.natives.get("?") {
                return self.give_up("unknown global or builtin property assigned");
            }
            let obj = &mut self.objs[o as usize];
            let any = self.types.widen(obj.any, x);
            if any != obj.any {
                obj.any = any;
                let r = obj.readers.clone();
                self.wake(r);
            }
        }
    }

    /// `v` reaches code the analysis does not follow: anything may be stored in it and its
    /// functions may be called with anything.
    pub(crate) fn escape(&mut self, at: &At, st: &mut State, v: Ty) {
        let v = self.publish(at, st, v);
        for o in self.types.get(v).objs.clone() {
            let obj = &mut self.objs[o as usize];
            if obj.escaped || matches!(obj.kind, Kind::Native(_)) {
                continue;
            }
            obj.escaped = true;
            let obj = &mut self.objs[o as usize];
            if obj.kind == Kind::Global {
                return self.give_up(&format!("global object escapes in {}:{}", at.f, at.pc));
            }
            let mut held: Vec<Ty> = vec![obj.any, obj.elems, obj.proto];
            held.extend(&obj.tuple);
            let props: Vec<Prop> = obj.props.values().cloned().collect();
            let mut woken = obj.readers.clone();
            for p in &props {
                held.push(p.all(&mut self.types));
                woken.extend(&p.readers);
            }
            (obj.any, obj.elems) = (self.any, self.any);
            let kind = obj.kind.clone();
            self.wake(woken);
            for t in held {
                self.escape(at, st, t);
            }
            if let Kind::Closure(_) = kind {
                let args = Args { list: Vec::new(), rest: Some(self.any) };
                let shared = At { exact: false, ..at.clone() };
                let c = self.enter(&shared, st, o, self.any, &args, false);
                if let Some(c) = c {
                    self.ctxs[c as usize].ret_escapes = true;
                    let r = self.ctxs[c as usize].ret;
                    self.escape(at, st, r);
                }
            }
        }
    }

    // ---- cells ---------------------------------------------------------------------------

    pub(crate) fn load_cell(&mut self, at: &At, st: &State, c: Ty) -> Ty {
        let mut r = NEVER;
        for o in self.types.get(c).objs.clone() {
            let x = if o & LOCAL != 0 {
                st.locals[&(o & !LOCAL)].cell.0
            } else {
                let when = at.when();
                let cell = &mut self.objs[o as usize].cell;
                cell.readers.insert(at.cx);
                cell.read(&mut self.types, &when).0
            };
            r = self.types.join(r, x);
        }
        r
    }

    pub(crate) fn store_cell(&mut self, at: &At, st: &mut State, c: Ty, x: Ty) {
        let objs = self.types.get(c).objs.clone();
        if let [o] = objs[..]
            && o & LOCAL != 0
        {
            st.locals.get_mut(&(o & !LOCAL)).expect("local cell").cell = Ty0(x);
            return;
        }
        let c = self.publish(at, st, c);
        let x = self.publish(at, st, x);
        let (time, exact) = (at.time.clone(), at.exact);
        for o in self.types.get(c).objs.clone() {
            let obj = &mut self.objs[o as usize];
            let mut changed = obj.cell.write(&mut self.types, time.clone(), exact, x);
            if let (true, true, true, Some(t)) = (obj.single, at.certain, objs.len() == 1, &time) {
                changed |= obj.cell.kill(t.clone(), t.clone());
            }
            if changed {
                let r = obj.cell.readers.clone();
                self.wake(r);
            }
        }
    }

    // ---- calls ---------------------------------------------------------------------------

    fn context(&mut self, clos: u32, this: Ty, once: Option<Time>) -> Result<u32, String> {
        let t = self.types.get(this);
        let key = if t.bits == 0 && t.objs.len() == 1 { t.objs[0] } else { NONE };
        if let Some(&c) = self.ctx_ids.get(&(clos, key, once.clone())) {
            return Ok(c);
        }
        let Kind::Closure(fn_id) = self.objs[clos as usize].kind else { return Err(format!("not a closure: {:?}", self.objs[clos as usize].kind)) };
        let id = self.ctxs.len() as u32;
        self.ctxs.push(Ctx {
            fn_id,
            clos,
            this: NEVER,
            args: Vec::new(),
            extra: NEVER,
            entry: None,
            first: once.clone(),
            once: once.clone(),
            called: false,
            ret: NEVER,
            exit: Exit::Never,
            must: BTreeMap::new(),
            callers: BTreeSet::new(),
            blocks: Vec::new(),
            ret_escapes: false,
            active: false,
        });
        self.ctx_ids.insert((clos, key, once), id);
        let c = &mut self.ctxs[id as usize];
        c.this = this;
        Ok(id)
    }

    /// Record a call of closure `clos`; the context to look at for its result.
    fn enter(&mut self, at: &At, st: &mut State, clos: u32, this: Ty, args: &Args, returns: bool) -> Option<u32> {
        let Kind::Closure(fn_id) = self.objs[clos as usize].kind else { return None };
        let once = at.time.clone().filter(|t| at.exact && at.certain && t.len() < 8);
        let id = match self.context(clos, this, once.clone()) {
            Ok(id) => id,
            Err(e) => {
                self.give_up(&e);
                return None;
            }
        };
        self.note(Event::Call(id));
        let meta = &self.funcs[fn_id as usize].fa.meta;
        let np = usize::from(meta.num_params);
        let n = if meta.flags & ibex_bc::FUNC_FLAG_NEEDS_ARGC != 0 { np.max(args.list.len()).min(16).max(np) } else { np };
        let first = at.time.clone();
        let mut dirty = false;
        let c = &mut self.ctxs[id as usize];
        let this = self.types.join(c.this, this);
        dirty |= std::mem::replace(&mut c.this, this) != this || !c.called;
        if c.args.len() < n {
            let missing = if c.called { self.undef } else { NEVER };
            c.args.resize(n, missing);
            dirty = true;
        }
        for k in 0..c.args.len() {
            let mut a = args.list.get(k).copied().unwrap_or(NEVER);
            if a == NEVER {
                a = self.undef;
                if let Some(r) = args.rest {
                    a = self.types.join(a, r);
                }
            }
            let j = self.types.widen(c.args[k], a);
            dirty |= std::mem::replace(&mut c.args[k], j) != j;
        }
        let over = args.list.iter().skip(c.args.len()).copied().chain(args.rest).fold(c.extra, |t, a| self.types.join(t, a));
        dirty |= std::mem::replace(&mut c.extra, over) != over;
        if c.once.is_none() {
            let earlier = match (&c.first, &first) {
                _ if !c.called => true,
                (None, _) => false,
                (_, None) => true,
                (Some(old), Some(new)) => new[..] < old[..],
            };
            if earlier {
                dirty |= c.first != first;
                c.first = first;
            }
        }
        c.called = true;
        if returns {
            c.callers.insert(at.cx);
        }
        if let Some(o) = State::locals_in(&self.types, this).first()
            && let Some(l) = st.locals.get(o).cloned()
        {
            let old = self.ctxs[id as usize].entry.take();
            let new = match &old {
                None => l,
                Some(e) => {
                    let (j, rest) = e.join(&mut self.types, &l);
                    for (n, t) in rest {
                        let t = self.publish(at, st, t);
                        self.store(at, st, *o, n, t, false);
                    }
                    j
                }
            };
            dirty |= old.as_ref() != Some(&new);
            self.ctxs[id as usize].entry = Some(new);
        }
        if dirty {
            if self.depth < 60 && !self.ctxs[id as usize].active {
                self.queued.remove(&id);
                self.queue.retain(|&q| q != id);
                self.step(id);
            } else {
                self.enqueue(id);
            }
        }
        Some(id)
    }

    /// Call closure `clos`. `None` when no call has returned yet.
    pub(crate) fn call_closure(&mut self, at: &At, st: &mut State, clos: u32, this: Ty, args: &Args, sole: bool) -> Option<Ty> {
        let mut args = args.clone();
        let local = State::locals_in(&self.types, this);
        let keep = match local[..] {
            [o] if sole && self.types.get(this).objs.len() == 1 && self.types.get(this).bits == 0 => Some(o),
            _ => None,
        };
        let this = if keep.is_some() { this } else { self.publish(at, st, this) };
        for a in args.list.iter_mut().chain(&mut args.rest) {
            *a = self.publish(at, st, *a);
        }
        // Publishing an argument that refers to the receiver publishes the receiver.
        let keep = keep.filter(|o| st.locals.contains_key(o));
        let this = match (keep, &local[..]) {
            (None, [o]) => rename(&mut self.types, this, o | LOCAL, *o),
            _ => this,
        };
        if let Some(o) = keep {
            // Objects only the receiver refers to stay out of the callee's sight.
            let held: Vec<Ty> = st.locals[&o].fields.iter().map(|f| f.1).chain([st.locals[&o].elems.0]).collect();
            for t in held {
                if !State::locals_in(&self.types, t).is_empty() {
                    self.publish(at, st, t);
                }
            }
        }
        let keep = keep.filter(|o| st.locals.contains_key(o));
        let this = match (keep, &local[..]) {
            (None, [o]) => rename(&mut self.types, this, o | LOCAL, *o),
            _ => this,
        };
        let id = self.enter(at, st, clos, this, &args, true)?;
        let c = &self.ctxs[id as usize];
        let (mut ret, exit, must) = (c.ret, c.exit.clone(), c.must.clone());
        if exit == Exit::Never {
            return None;
        }
        if let Some(o) = keep {
            match exit {
                Exit::Local(l) => {
                    st.locals.insert(o, l);
                }
                _ => {
                    st.locals.remove(&o);
                    st.rename(&mut self.types, o | LOCAL, o);
                    ret = rename(&mut self.types, ret, o | LOCAL, o);
                }
            }
        }
        if at.exact && sole {
            st.must.extend(must);
        }
        Some(ret)
    }

    /// Record one way out of context `cx`.
    pub(crate) fn leave(&mut self, at: &At, st: &mut State, ret: Ty) {
        let me = self.types.get(self.ctxs[at.cx as usize].this).objs.first().copied().filter(|o| o & LOCAL != 0).map(|o| o & !LOCAL);
        let mut ret = ret;
        for o in State::locals_in(&self.types, ret) {
            if Some(o) != me {
                self.publish_obj(at, st, o);
                ret = rename(&mut self.types, ret, o | LOCAL, o);
            }
        }
        let mine = me.and_then(|o| st.locals.get(&o).cloned());
        let exit = match (&self.ctxs[at.cx as usize].exit, mine) {
            (Exit::Never | Exit::Local(_), None) | (Exit::Shared, _) => {
                if let Some(o) = me {
                    self.publish_obj(at, st, o);
                    ret = rename(&mut self.types, ret, o | LOCAL, o);
                }
                Exit::Shared
            }
            (Exit::Never, Some(l)) => {
                let mut l = l;
                // What the receiver holds must be visible to the caller.
                for f in &mut l.fields {
                    f.1 = self.publish_but(at, st, f.1, me);
                }
                l.elems.0 = self.publish_but(at, st, l.elems.0, me);
                Exit::Local(l)
            }
            (Exit::Local(old), Some(l)) => {
                let old = old.clone();
                let mut l = l;
                for f in &mut l.fields {
                    f.1 = self.publish_but(at, st, f.1, me);
                }
                l.elems.0 = self.publish_but(at, st, l.elems.0, me);
                let (j, rest) = old.join(&mut self.types, &l);
                for (n, t) in rest {
                    self.store(at, st, me.unwrap(), n, t, false);
                }
                Exit::Local(j)
            }
        };
        let c = &mut self.ctxs[at.cx as usize];
        let r = self.types.widen(c.ret, ret);
        let first = c.exit == Exit::Never;
        let must: BTreeMap<(u32, u32), Time> = if first {
            st.must.clone()
        } else {
            c.must.iter().filter_map(|(k, t)| st.must.get(k).map(|u| (*k, if t[..] < u[..] { t.clone() } else { u.clone() }))).collect()
        };
        let mut changed = c.exit != exit || c.must != must;
        (c.exit, c.must) = (exit, must);
        changed |= std::mem::replace(&mut c.ret, r) != r;
        let (callers, escapes) = (c.callers.clone(), c.ret_escapes);
        if changed {
            self.wake(callers);
        }
        if escapes {
            self.escape(at, st, r);
        }
    }

    fn publish_but(&mut self, at: &At, st: &mut State, t: Ty, me: Option<u32>) -> Ty {
        let mut t = t;
        for o in State::locals_in(&self.types, t) {
            if Some(o) != me {
                self.publish_obj(at, st, o);
                t = rename(&mut self.types, t, o | LOCAL, o);
            }
        }
        t
    }

    pub(crate) fn throw(&mut self, at: &At, st: &mut State, v: Ty) {
        let v = self.publish(at, st, v);
        let t = self.types.join(self.thrown, v);
        if std::mem::replace(&mut self.thrown, t) != t {
            let r = self.thrown_readers.clone();
            self.wake(r);
        }
    }

    pub(crate) fn caught(&mut self, at: &At) -> Ty {
        self.thrown_readers.insert(at.cx);
        let unk = self.types.bits(UNK);
        self.types.join(self.thrown, unk)
    }
}

/// Where the interpretation is.
#[derive(Clone, Debug)]
pub(crate) struct At {
    pub(crate) cx: u32,
    pub(crate) f: u32,
    pub(crate) pc: usize,
    /// When the instruction runs, if `exact`, or the earliest moment it can.
    pub(crate) time: Option<Time>,
    pub(crate) exact: bool,
    /// Given that the function is called, the instruction surely runs.
    pub(crate) certain: bool,
    /// Object whose constructor is running, to tell apart what each object owns.
    pub(crate) owner: u32,
}

impl At {
    fn when(&self) -> When {
        When { from: self.time.clone(), to: self.time.clone().filter(|_| self.exact) }
    }
}
