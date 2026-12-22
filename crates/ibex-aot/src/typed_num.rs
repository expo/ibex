//! Bodies of the typed tier for functions that compute with doubles, and for the functions around
//! them. A register is a slot and a double in C locals, so a number gets a box only when it is
//! stored into an object. Next to each register stands the class its object was seen to have, and
//! Clang removes the tests that repeat. `new` runs the constructor on C locals and allocates last.
//!
//! Field access, `new` and write barriers here repeat those of `typed.rs`: a change of the slot
//! layout or of the barrier must be made in both.
//!
//! @ref LLP 0024#118-numbers-in-registers — bodies with unboxed numbers

use crate::analyze::{DecodedOp::*, FuncAnalysis, op_use_def};
use crate::closed_world::{ANY, DBL, Types, def_before, defines, forwards_to, name, path_at, proto_class};
use crate::typed::{Body, Plan};
use crate::typed_emit::{basic, bits, smi};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write;

/// How a function of this kind is called.
pub(crate) struct NumFn {
    /// Parameters passed as doubles.
    params: Vec<bool>,
    /// Returns a double.
    ret: bool,
}

/// What a body of this kind needs besides the fields of `Body`.
#[derive(Default)]
pub(crate) struct NumBody {
    /// Parameter list after the five common ones.
    sig: String,
    /// Declarations of the registers, for a call and for a start at a loop header.
    decls: [String; 2],
    /// Methods that the constructors of its `new` forward to.
    pub(crate) inits: BTreeSet<u32>,
    /// `(class, parent, name)`: the name is absent from the prototype of the class, and the
    /// prototype of that one is the parent's.
    pub(crate) inherits: BTreeSet<(usize, usize, u16)>,
    /// Functions of `Math` it calls: name and builtin.
    pub(crate) maths: BTreeSet<(u16, &'static str)>,
    /// Lengths of the arguments objects those constructors no longer make, one bit each.
    args: u32,
    /// Frames that ordinary code would stack above this one inside a `new`.
    pub(crate) depth: usize,
}

/// Names the tier looks up at run time, and the number of reads with a cache of their own.
#[derive(Default)]
pub(crate) struct Sites {
    pub(crate) sids: BTreeSet<u16>,
    pub(crate) count: usize,
}

/// What a property read or a call through it finds.
enum Target {
    /// A method read from the prototype object itself.
    Fixed(u32),
    /// `Math.f` with its number of arguments, builtin id and C function.
    Math(usize, &'static str, &'static str),
    /// The method of each class in the mask.
    Methods(u32),
}

const MATH: [(&str, usize, &str, &str); 8] = [
    ("abs", 1, "BID_MATH_ABS", "fabs"),
    ("floor", 1, "BID_MATH_FLOOR", "floor"),
    ("ceil", 1, "BID_MATH_CEIL", "ceil"),
    ("trunc", 1, "BID_MATH_TRUNC", "trunc"),
    ("sqrt", 1, "BID_MATH_SQRT", "sqrt"),
    ("pow", 2, "BID_MATH_POW", "tn_pow"),
    ("max", 2, "BID_MATH_MAX", "tn_max"),
    ("min", 2, "BID_MATH_MIN", "tn_min"),
];

/// One body, or the body of a constructor inside it.
struct Cx<'p, 'v, 'a> {
    plan: &'p Plan<'v, 'a>,
    all: &'p [Option<FuncAnalysis>],
    fa: &'p FuncAnalysis,
    /// Label prefix.
    tag: String,
    /// Inside a constructor: the `new` to run again after a failed check, and the class.
    new: Option<(usize, usize)>,
    /// How many constructors this one runs inside.
    building: u32,
}

#[derive(Default)]
struct Out {
    body: Body,
    num: NumBody,
    deopts: BTreeSet<usize>,
    news: usize,
    /// Sets of live registers that some way out of the body writes into the frame.
    saves: Vec<Vec<u8>>,
}

fn set_num(dst: u8, e: &str) -> String {
    format!("{{double e_={e};d{dst}=e_;r{dst}=SV_DBL;k{dst}=0u;}}")
}

fn set_bool(dst: u8, e: &str) -> String {
    format!("r{dst}=({e})?SV_TRUE:SV_FALSE;k{dst}=0u;")
}

#[allow(clippy::too_many_arguments)]
impl<'a> Cx<'_, '_, 'a> {
    fn name(&self, atom: u16) -> Option<&'a [u8]> {
        name(self.plan.view, u32::from(atom))
    }

    /// Label of the exit for a failed check at `pc`.
    fn exit(&self, out: &mut Out, pc: usize) -> String {
        let pc = self.new.map_or(pc, |n| n.0);
        out.deopts.insert(pc);
        format!("goto D{pc};")
    }

    fn num(&self, reg: u8, x: &str, exit: &str) -> String {
        format!("double {x};if(__builtin_expect(!tn_num(cage,r{reg},d{reg},&{x}),0)){exit}")
    }

    fn boxed(&self, reg: u8, exit: &str) -> String {
        format!("if(r{reg}==SV_DBL&&!tn_box(vm,cage,&r{reg},d{reg})){exit}")
    }

    fn narrow(&self, pos: usize, reg: u8, cands: u32) -> u32 {
        match self.plan.flows[&self.fa.fn_id][pos][reg as usize] {
            h if h & ANY == 0 && cands & h != 0 => cands & h,
            _ => cands,
        }
    }

    /// Make sure that the object in `reg` has one of the classes in `mask`.
    fn class(&self, out: &mut Out, reg: u8, mask: u32, exit: &str) -> String {
        out.body.classes |= mask;
        if mask.count_ones() == 1 {
            let c = mask.trailing_zeros() as usize;
            let other = if self.plan.fixed(c) { format!("ty_header(cage,r{reg})!=ty_s[{c}]") } else { format!("!tn_fam(cage,r{reg},{c}u)") };
            return format!("if(k{reg}!={0}u){{if(__builtin_expect((r{reg}&7u)||!r{reg}||{other},0)&&tn_learn(vm,r{reg},{mask}u)!={0}u){exit}k{reg}={0}u;}}", c + 1);
        }
        let known: String = bits(mask)
            .map(|c| if self.plan.fixed(c) { format!("h_==ty_s[{c}]?{}u:", c + 1) } else { format!("h_&&tn_fam(cage,r{reg},{c}u)?{}u:", c + 1) })
            .collect();
        format!(
            "if(!({}u>>k{reg}&1u)){{uint64_t h_=(r{reg}&7u)||!r{reg}?0u:ty_header(cage,r{reg});k{reg}={known}tn_learn(vm,r{reg},{mask}u);if(__builtin_expect(!k{reg},0)){exit}}}",
            u64::from(mask) << 1
        )
    }

    fn method(&self, c: usize, n: &[u8]) -> Option<u32> {
        let classes = &self.plan.classes;
        let f = classes[defines(classes, c, n)?].methods[n].1;
        (!classes[c].fields.iter().any(|f| f.0 == n) && self.plan.num.contains_key(&f)).then_some(f)
    }

    /// Have entry check that each class in `mask` finds its method `atom` where `method` says.
    fn inherit(&self, out: &mut Out, mask: u32, atom: u16) {
        let Some(nm) = self.name(atom) else { return };
        for mut c in bits(mask) {
            while !self.plan.classes[c].methods.contains_key(nm) {
                let Some(p) = self.plan.classes[c].parent else { break };
                out.num.inherits.insert((c, p, atom));
                out.body.classes |= 1 << p;
                c = p;
            }
        }
    }

    /// What reading `atom` of `obj` at `pos` finds when a call uses it.
    fn target(&self, pos: usize, obj: u8, atom: u16) -> Option<Target> {
        let nm = self.name(atom)?;
        if let Some(p) = path_at(self.fa, pos, obj) {
            if let Some(c) = proto_class(self.plan.view, &self.plan.classes, &p) {
                return self.method(c, nm).filter(|_| self.plan.classes[c].methods.contains_key(nm)).map(Target::Fixed);
            }
            if p.len() == 1 && self.name(p[0]) == Some(b"Math") {
                return MATH.iter().find(|m| m.0.as_bytes() == nm).map(|m| Target::Math(m.1, m.2, m.3));
            }
        }
        let mask = self.narrow(pos, obj, self.plan.mask(|c| self.method(c, nm).is_some()));
        (1..=4).contains(&mask.count_ones()).then_some(Target::Methods(mask))
    }

    /// The call that is the only user of the property `dst` read from `obj` at `pos`.
    fn call_of(&self, pos: usize, dst: u8, obj: u8) -> Option<usize> {
        for (j, i) in self.fa.insts.iter().enumerate().skip(pos + 1) {
            let (uses, defs) = op_use_def(i.op, self.fa.meta.num_regs);
            if i.op.jump_target().is_some() || self.fa.label_pcs.contains(&i.pc) {
                return None;
            }
            if uses.contains(dst) {
                let ok = match i.op {
                    CallThis0 { callee, this_r, .. } => callee == dst && this_r == obj,
                    CallThis1 { callee, this_r, a0, .. } => callee == dst && this_r == obj && a0 != dst,
                    CallThis2 { callee, this_r, a0, a1, .. } => callee == dst && this_r == obj && a0 != dst && a1 != dst,
                    Call { base, .. } => base == dst && base + 1 == obj,
                    _ => false,
                };
                return (ok && (defs.contains(dst) || !self.fa.live_after[j].contains(dst))).then_some(j);
            }
            if defs.contains(obj) || defs.contains(dst) {
                return None;
            }
        }
        None
    }

    /// The global `atom`, read at `pos`, where entry has checked it for the property read that uses
    /// it next: the start of the path to a class, or `Math`. Also the class whose check covers it.
    fn checked_global(&self, pos: usize, dst: u8, atom: u16) -> Option<(String, u32)> {
        let (at, obj, next) = self.fa.insts.iter().enumerate().skip(pos + 1).find_map(|(j, i)| {
            op_use_def(i.op, self.fa.meta.num_regs).0.contains(dst).then_some(match i.op {
                GetById { obj, atom, .. } | CallProp1 { obj, atom, .. } | CallProp2 { obj, atom, .. } if obj == dst => Some((j, obj, atom)),
                _ => None,
            })
        })??;
        let path = path_at(self.fa, at, obj).filter(|p| p[..] == [atom])?;
        if matches!(self.target(at, obj, next), Some(Target::Math(..))) {
            let call = !matches!(self.fa.insts[at].op, GetById { .. });
            let dst = op_use_def(self.fa.insts[at].op, self.fa.meta.num_regs).1.iter().next()?;
            return (call || self.call_of(at, dst, obj).is_some()).then(|| ("ty_wv[TY_MW]".to_owned(), 0));
        }
        let longer = [path[0], next];
        self.plan.classes.iter().position(|c| c.path.starts_with(&longer)).map(|c| (format!("ty_wv[{c}]"), 1 << c))
    }

    fn site(&self, sites: &mut Sites, atom: u16) -> String {
        sites.sids.insert(atom);
        sites.count += 1;
        format!("&tn_site[{}],{atom}u", sites.count - 1)
    }

    /// The store of `r<val>`, a slot by now, at `addr` inside the cell `cell`.
    fn store(cell: &str, addr: &str, val: &str) -> String {
        format!("memcpy(cage+{addr},&{val},4);if(__builtin_expect({cell}-vm->nursery_start>=vm->nursery_size,0)&&{val}-vm->nursery_start<vm->nursery_size&&!(rd_u32(cage+{cell})&FLAG_REMEMBERED))ty_barrier(vm,{cell},{val});")
    }

    fn get(&self, out: &mut Out, sites: &mut Sites, pos: usize, dst: u8, obj: u8, atom: u16, exit: &str) -> Option<String> {
        let nm = self.name(atom)?;
        let classes = &self.plan.classes;
        if self.this_regs().contains(&obj) {
            let c = self.new?.1;
            let k = classes[c].fields.iter().position(|f| f.0 == nm).filter(|&k| k < classes[c].base)?;
            return Some(format!("if(f{k}==SV_EMPTY){exit}r{dst}=f{k};d{dst}=g{k};k{dst}=h{k};"));
        }
        if self.call_of(pos, dst, obj).is_some()
            && let Some(t) = self.target(pos, obj, atom)
        {
            return Some(match t {
                Target::Fixed(f) => {
                    let p = path_at(self.fa, pos, obj)?;
                    out.body.classes |= 1 << proto_class(self.plan.view, classes, &p)?;
                    out.body.callees.insert(f);
                    format!("r{dst}=255u|{f}u<<10;k{dst}=0u;")
                }
                Target::Math(_, bid, _) => {
                    out.num.maths.insert((atom, bid));
                    format!("r{dst}=ty_wv[TY_MW+2u+TY_MF_{atom}];k{dst}=0u;")
                }
                Target::Methods(m) => {
                    self.inherit(out, m, atom);
                    let check = self.class(out, obj, m, exit);
                    let ids: Vec<(usize, u32)> = bits(m).map(|c| (c, self.method(c, nm).unwrap())).collect();
                    out.body.callees.extend(ids.iter().map(|x| x.1));
                    let (last, rest) = ids.split_last().unwrap();
                    let pick: String = rest.iter().map(|(c, f)| format!("k{obj}=={}u?{f}u:", c + 1)).collect();
                    format!("{check}r{dst}=255u|({pick}{}u)<<10;k{dst}=0u;", last.1)
                }
            });
        }
        // A constructor, its prototype, or an object on the path to it: entry has checked them.
        if let Some(mut p) = path_at(self.fa, pos, obj) {
            p.push(atom);
            if let Some(c) = proto_class(self.plan.view, classes, &p) {
                out.body.classes |= 1 << c;
                return Some(format!("r{dst}=ty_pv[{c}];k{dst}=0u;"));
            }
            if let Some(c) = classes.iter().position(|c| c.path.starts_with(&p)) {
                out.body.classes |= 1 << c;
                return Some(format!("r{dst}=ty_wv[TY_NG+TY_CS*{c}u+7u+2u*{}u];k{dst}=0u;", p.len() - 2));
            }
        }
        let has = self.plan.mask(|c| self.plan.slot(c, nm).is_some());
        let h = self.plan.flows[&self.fa.fn_id][pos][obj as usize];
        let m = if h & ANY != 0 { 0 } else if h == 0 { has } else { has & h };
        let family = bits(m).any(|c| !self.plan.fixed(c));
        if m == 0 || m.count_ones() > if family { 1 } else { 4 } {
            return Some(format!("if(__builtin_expect(!tn_own(vm,cage,r{obj},{},&r{dst}),0)){exit}r{dst}=tn_slot(r{dst});k{dst}=0u;", self.site(sites, atom)));
        }
        let check = self.class(out, obj, m, exit);
        if let Some((c, k)) = self.plan.extra(m, nm) {
            let absent = if classes[c].defaults.contains(nm) { format!("x_=ty_pd[{c}][{k}];") } else { exit.to_owned() };
            return Some(format!("{check}{{uint32_t s_=ty_sl[ty_ent(cage,r{obj})][{k}],x_;if(s_<254u)x_=rd_u32(cage+r{obj}+OFF_OBJ_SLOTS+4u*s_);else {absent}r{dst}=tn_slot(x_);k{dst}=0u;}}"));
        }
        let slots: Vec<(usize, usize)> = bits(m).map(|c| (c, self.plan.slot(c, nm).unwrap())).collect();
        Some(format!("{check}r{dst}=tn_slot(rd_u32(cage+r{obj}+OFF_OBJ_SLOTS+4u*({})));k{dst}=0u;", pick_slot(obj, &slots)))
    }

    fn put(&self, out: &mut Out, pos: usize, obj: u8, val: u8, atom: u16, exit: &str) -> Option<String> {
        let nm = self.name(atom)?;
        if let Some((_, c)) = self.new {
            let k = self.plan.slot(c, nm).filter(|&k| k < self.plan.classes[c].base && self.this_regs().contains(&obj))?;
            return Some(format!("f{k}=r{val};g{k}=d{val};h{k}=k{val};"));
        }
        if self.plan.on_path(atom) {
            return None;
        }
        let m = self.narrow(pos, obj, self.plan.mask(|c| self.plan.slot(c, nm).is_some()));
        let family = bits(m).any(|c| !self.plan.fixed(c));
        if m == 0 || m.count_ones() > if family { 1 } else { 4 } {
            return None;
        }
        let head = format!("{}{}", self.class(out, obj, m, exit), self.boxed(val, exit));
        let (cell, v) = (format!("r{obj}"), format!("r{val}"));
        if let Some((c, k)) = self.plan.extra(m, nm) {
            return Some(format!(
                "{head}{{uint32_t s_=ty_sl[ty_ent(cage,r{obj})][{k}];if(s_>=254u&&(s_==254u||(s_=ty_add(vm,r{obj},{c},{k}))==254u)){exit}{}}}",
                Self::store(&cell, &format!("r{obj}+OFF_OBJ_SLOTS+4u*s_"), &v)
            ));
        }
        let slots: Vec<(usize, usize)> = bits(m).map(|c| (c, self.plan.slot(c, nm).unwrap())).collect();
        Some(format!("{head}{}", Self::store(&cell, &format!("r{obj}+OFF_OBJ_SLOTS+4u*({})", pick_slot(obj, &slots)), &v)))
    }

    /// Registers that hold the instance under construction for the whole constructor.
    fn this_regs(&self) -> BTreeSet<u8> {
        if self.new.is_none() {
            return BTreeSet::new();
        }
        let defs = |r: u8| self.fa.insts.iter().filter(move |i| op_use_def(i.op, self.fa.meta.num_regs).1.contains(r));
        (self.fa.meta.num_params as u8..self.fa.meta.num_regs as u8).filter(|&r| defs(r).count() > 0 && defs(r).all(|i| matches!(i.op, LoadThis(_)))).collect()
    }

    /// `new C(args)` with the constructor run on C locals. Returns the code that leaves the new
    /// object in `o_`, and its price in fuel.
    fn construct(&self, out: &mut Out, sites: &mut Sites, pos: usize, base: u8, argc: u8, exit: &str) -> Option<(usize, String, u32)> {
        let path = path_at(self.fa, pos, base)?;
        let c = self.plan.classes.iter().position(|c| c.path == path)?;
        let class = &self.plan.classes[c];
        // Each level can hold several `new`s, and a constructor can make its own class: stop at 4.
        if self.building >= 4 {
            return None;
        }
        let fa = self.all[class.init as usize].as_ref().filter(|fa| basic(fa, false, false))?;
        if class.base == 0 || argc > 15 {
            return None;
        }
        out.news += 1;
        let tag = format!("N{}_", out.news);
        let inner = Cx { plan: self.plan, all: self.all, fa, tag: tag.clone(), new: Some((self.new.map_or(self.fa.insts[pos].pc, |n| n.0), c)), building: self.building + 1 };
        let (np, n) = (fa.meta.num_params, fa.meta.num_regs);
        let mut code = String::new();
        for k in 0..np {
            let _ = match u8::try_from(k).ok().filter(|&k| k < argc) {
                Some(k) => write!(code, "uint32_t x{k}=r{0},w{k}=k{0};double z{k}=d{0};", base + 2 + k),
                None => write!(code, "uint32_t x{k}=SV_UNDEFINED,w{k}=0u;double z{k}=0.0;"),
            };
        }
        for k in 0..class.base {
            let _ = write!(code, "uint32_t f{k}=SV_EMPTY,h{k}=0u;double g{k}=0.0;");
        }
        code.push('{');
        for r in 0..n {
            let _ = if r < np { write!(code, "uint32_t r{r}=x{r},k{r}=w{r};double d{r}=z{r};") } else { write!(code, "uint32_t r{r}=SV_UNDEFINED,k{r}=0u;double d{r}=0.0;") };
        }
        let mut cost = 1;
        out.body.news |= 1 << c;
        out.body.classes |= 1 << c;
        let mut depth = 1;
        if class.init != class.ctor {
            (cost, depth) = (2, 2);
            out.num.inits.insert(class.init);
            out.num.args |= 1 << argc;
        }
        let before = std::mem::take(&mut out.num.depth);
        for (p, i) in fa.insts.iter().enumerate() {
            if fa.label_pcs.contains(&i.pc) {
                let _ = write!(code, "{tag}{}:;", i.pc);
            }
            let line = match i.op {
                LoadThis(d) => inner.this_regs().contains(&d).then(String::new)?,
                RetUndef => format!("goto {tag}e;"),
                Construct { dst, base, argc } => {
                    // The instance under construction lives in C locals, so it cannot be an argument.
                    // The fuel of a nested `new` is charged with the outer one, so it must always run.
                    let past = fa.insts[..p].iter().any(|q| matches!(q.op, RetUndef) || q.op.jump_target().is_some_and(|t| t > i.pc));
                    if past || (base..=base + 1 + argc).any(|r| inner.this_regs().contains(&r)) {
                        return None;
                    }
                    let (c, new, price) = inner.construct(out, sites, p, base, argc, exit)?;
                    cost += price;
                    format!("{{uint32_t o_;{new}r{dst}=o_;k{dst}={}u;}}", c + 1)
                }
                op => {
                    let forward = op.jump_target().is_none_or(|t| t > i.pc);
                    let pure = !matches!(op, PutGlobalById { .. } | PutByVal { .. } | CallProp0 { .. } | CallProp1 { .. } | CallProp2 { .. } | CallThis0 { .. } | CallThis1 { .. } | CallThis2 { .. } | Call { .. } | Ret(_));
                    let uses = op_use_def(op, n).0;
                    let escapes = !matches!(op, GetById { .. }) && inner.this_regs().iter().any(|&r| uses.contains(r) && !matches!(op, PutById { obj, val, .. } if obj == r && val != r));
                    // Fields get their slots in the order they are first set, so each first store
                    // must run on every path: no jump before it, `Jmp` included, may go past it.
                    let first = match op {
                        PutById { obj, atom, .. } if inner.this_regs().contains(&obj) => fa.insts[..p].iter().all(|q| !matches!(q.op, PutById { obj: o, atom: a, .. } if o == obj && a == atom)),
                        _ => false,
                    };
                    let past = fa.insts[..p].iter().any(|q| matches!(q.op, RetUndef) || q.op.jump_target().is_some_and(|t| t > i.pc));
                    if !forward || !pure || escapes || (first && past) {
                        return None;
                    }
                    inner.op(out, sites, p)?
                }
            };
            code.push_str(&line);
        }
        out.num.depth = before.max(depth + out.num.depth);
        let _ = write!(code, "{tag}e:;}}");
        for k in 0..class.base {
            let _ = write!(code, "if(f{k}==SV_EMPTY||(f{k}==SV_DBL&&!tn_box(vm,cage,&f{k},g{k}))){exit}");
        }
        let _ = write!(code, "if(__builtin_expect(!ty_new(vm,cage,{c},{}u,&o_),0)){{ty_cur->misses--;{exit}}}", class.base);
        for k in 0..class.base {
            let _ = write!(code, "memcpy(cage+o_+OFF_OBJ_SLOTS+{}u,&f{k},4);", 4 * k);
        }
        Some((c, format!("{{{code}}}"), cost))
    }

    fn jump(&self, out: &mut Out, pc: usize, target: usize) -> String {
        if target > pc {
            return format!("goto {}{target};", self.tag);
        }
        let id = self.fa.fn_id;
        out.body.exits.insert(target);
        format!(
            "{{if(__builtin_expect(--budget==0u,0)&&!(budget=ibex_slow_budget(vm))){{vm->fp=fp;vm->cur_ip=vm->funcs[{id}].code+{target};vm->paused_regs=regs;vm->paused_ics=vm->funcs[{id}].ics;vm->fuel_budget_left=0u;st_=2u;{}}}goto P{target};}}",
            self.leave(out, self.fa.live_in_at_pc(target))
        )
    }

    /// Leave the body with status `st_` once the registers in `live` are in the frame. Exits with
    /// the same registers share the code.
    fn leave(&self, out: &mut Out, live: crate::analyze::RegSet) -> String {
        let live: Vec<u8> = (0..self.fa.meta.num_regs as u8).filter(|&r| live.contains(r)).collect();
        let k = out.saves.iter().position(|s| *s == live).unwrap_or_else(|| {
            out.saves.push(live);
            out.saves.len() - 1
        });
        format!("goto F{k};")
    }

    /// A call whose targets are known: `(test on the class of the receiver, function)` for each.
    fn call(&self, out: &mut Out, pos: usize, dst: u8, this: u8, args: &[u8], targets: &[(Option<usize>, u32)], exit: &str) -> Option<String> {
        let i = &self.fa.insts[pos];
        let (id, n) = (self.fa.fn_id, self.fa.meta.num_regs);
        let mut live = self.fa.live_after[pos];
        live.remove(dst);
        let mut ret = None;
        let mut arms = String::new();
        for (j, &(c, f)) in targets.iter().enumerate() {
            let nf = &self.plan.num[&f];
            if *ret.get_or_insert(nf.ret) != nf.ret {
                return None;
            }
            out.body.callees.insert(f);
            let (mut prep, mut pass) = (String::new(), String::new());
            for (k, &num) in nf.params.iter().enumerate() {
                match (args.get(k), num) {
                    (Some(&r), true) => {
                        prep += &self.num(r, &format!("x{k}"), exit);
                        let _ = write!(pass, ",x{k}");
                    }
                    (Some(&r), false) => {
                        prep += &self.boxed(r, exit);
                        let _ = write!(pass, ",r{r},k{r}");
                    }
                    (None, true) => return None,
                    (None, false) => pass += ",SV_UNDEFINED,0u",
                }
            }
            if let (Some(c), true) = (c, j + 1 < targets.len()) {
                let _ = write!(arms, "if(k{this}=={}u)", c + 1);
            }
            if self.plan.cyclic.contains(&f) {
                let _ = write!(prep, "if(fp>=ty_top){exit}");
            }
            let vals: Vec<String> = args.iter().map(|r| format!("tn_reg(vm,cage,r{r},d{r})")).collect();
            let _ = write!(
                arms,
                "{{{prep}cf_={f}u;if(__builtin_expect(--budget==0u,0)&&!(budget=ibex_slow_budget(vm))){{uint64_t v_[]={{{}}};t=tn_pause(vm,fp+1,regs+{n},{f}u,v_,{}u);}}else t=tn_{f}(vm,cage,fp+1,regs+{n},budget,r{this},k{this}{pass});}}{}",
                if vals.is_empty() { "0u".to_owned() } else { vals.join(",") },
                vals.len(),
                if j + 1 < targets.len() { "else " } else { "" }
            );
        }
        out.body.exits.insert(i.pc + i.len);
        let result = if ret? { set_num(dst, "tn_retval(t)") } else { format!("r{dst}=tn_slot(t.v);k{dst}=t.pad;") };
        Some(format!(
            "{{TyRet t;uint32_t cf_;{arms}if(__builtin_expect(t.st,0)){{ty_frame(vm,fp+1,regs,regs+{n},cf_,PTAG_OBJECT|ty_closure(vm,cf_),tn_reg(vm,cage,r{this},d{this}),vm->funcs[{id}].code+{},{dst}u|{}u<<8,{id}u);st_=t.st;{}}}budget=t.b;{result}}}",
            i.pc + i.len,
            i.len,
            self.leave(out, live)
        ))
    }

    /// A call of the method `atom` of `this`, read at `at`.
    fn call_method(&self, out: &mut Out, at: usize, pos: usize, dst: u8, this: u8, atom: u16, args: &[u8], exit: &str) -> Option<String> {
        let nm = self.name(atom)?;
        match self.target(at, this, atom)? {
            Target::Fixed(f) => self.call(out, pos, dst, this, args, &[(None, f)], exit),
            Target::Methods(m) => {
                let t: Vec<_> = bits(m).map(|c| (Some(c), self.method(c, nm).unwrap())).collect();
                self.call(out, pos, dst, this, args, &t, exit)
            }
            Target::Math(argc, _, f) => {
                if args.len() != argc {
                    return None;
                }
                let nums: String = args.iter().enumerate().map(|(k, &r)| self.num(r, &format!("x{k}"), exit)).collect();
                let pass: Vec<String> = (0..argc).map(|k| format!("x{k}")).collect();
                Some(format!("{{{nums}{}}}", set_num(dst, &format!("{f}({})", pass.join(",")))))
            }
        }
    }

    /// C code for the instruction at `pos`, or `None` when ordinary code has to run it.
    fn op(&self, out: &mut Out, sites: &mut Sites, pos: usize) -> Option<String> {
        let i = &self.fa.insts[pos];
        let pc = i.pc;
        let exit = &self.exit(out, pc);
        let flow = &self.plan.flows[&self.fa.fn_id][pos];
        let dbl = |r: u8| flow[r as usize] & DBL != 0;
        let arith = |dst: u8, a: u8, b: u8, e: &str, ints: Option<&str>| {
            let wide = format!("{}{}{}", self.num(a, "x", exit), self.num(b, "y", exit), set_num(dst, e));
            Some(match ints.filter(|_| !dbl(a) && !dbl(b)) {
                Some(ints) => format!("{{int64_t p_;if((r{a}&7u)==STAG_SMI&&(r{b}&7u)==STAG_SMI&&{ints}&&p_>=-268435456&&p_<=268435455){{r{dst}=((uint32_t)p_<<3)|STAG_SMI;k{dst}=0u;}}else{{{wide}}}}}"),
                None => format!("{{{wide}}}"),
            })
        };
        let int = |dst: u8, a: u8, b: Option<u8>, e: &str| {
            let nums = format!("{}{}", self.num(a, "x", exit), b.map_or(String::new(), |b| self.num(b, "y", exit)));
            Some(format!("{{{nums}double p_=(double)({e});d{dst}=p_;if(!pack_sv_noalloc(f64_to_u64(p_),&r{dst}))r{dst}=SV_DBL;k{dst}=0u;}}"))
        };
        let test = |f: &str, a: u8, b: u8| format!("uint32_t c_=tn_{f}(cage,r{a},d{a},r{b},d{b});if(__builtin_expect(c_>1u,0)){exit}");
        let same = |strict: u8, a: u8, b: u8| format!("uint32_t c_=tn_eq(vm,cage,{strict},r{a},d{a},r{b},d{b});if(__builtin_expect(c_>1u,0)){exit}");
        let constant = |dst: u8, v: String| Some(format!("r{dst}={v};k{dst}=0u;"));
        let method = |callee: u8, this: u8| {
            let at = def_before(self.fa, pos, callee)?;
            match self.fa.insts[at].op {
                GetById { obj, atom, .. } if obj == this && self.call_of(at, callee, obj) == Some(pos) => Some((at, atom)),
                _ => None,
            }
        };
        // A property read that belongs to the call itself comes with the checks of the read.
        let prop = |out: &mut Out, dst: u8, obj: u8, atom: u16, args: &[u8]| {
            let check = match self.target(pos, obj, atom)? {
                Target::Methods(m) => {
                    self.inherit(out, m, atom);
                    self.class(out, obj, m, exit)
                }
                Target::Math(_, bid, _) => {
                    out.num.maths.insert((atom, bid));
                    String::new()
                }
                Target::Fixed(_) => {
                    let p = path_at(self.fa, pos, obj)?;
                    out.body.classes |= 1 << proto_class(self.plan.view, &self.plan.classes, &p)?;
                    String::new()
                }
            };
            Some(format!("{check}{}", self.call_method(out, pos, pos, dst, obj, atom, args, exit)?))
        };
        match i.op {
            LoadThis(d) => Some(format!("r{d}=tv;k{d}=tk;")),
            Mov { dst, src } => Some(format!("r{dst}=r{src};d{dst}=d{src};k{dst}=k{src};")),
            LoadNull(d) => constant(d, "SV_NULL".into()),
            LoadUndef(d) => constant(d, "SV_UNDEFINED".into()),
            LoadTrue(d) => constant(d, "SV_TRUE".into()),
            LoadFalse(d) => constant(d, "SV_FALSE".into()),
            LoadZero(d) => constant(d, "STAG_SMI".into()),
            LoadI8 { dst, imm } => constant(dst, format!("{}u", smi(i32::from(imm))?)),
            LoadI32 { dst, imm } => constant(dst, format!("{}u", smi(imm)?)),
            LoadConstF64 { dst, idx } => Some(set_num(dst, &format!("u64_to_f64(UINT64_C({:#x}))", self.plan.view.const_f64(idx)?.to_bits()))),
            Add { dst, a, b } | AddN { dst, a, b } => arith(dst, a, b, "x+y", Some(&format!("((p_=(int64_t)ty_int(r{a})+ty_int(r{b})),1)"))),
            Sub { dst, a, b } | SubN { dst, a, b } => arith(dst, a, b, "x-y", Some(&format!("((p_=(int64_t)ty_int(r{a})-ty_int(r{b})),1)"))),
            Mul { dst, a, b } | MulN { dst, a, b } => arith(dst, a, b, "x*y", Some(&format!("(p_=(int64_t)ty_int(r{a})*ty_int(r{b}))!=0"))),
            Div { dst, a, b } | DivN { dst, a, b } => arith(dst, a, b, "x/y", None),
            Mod { dst, a, b } => arith(dst, a, b, "aot_fmod(x,y)", None),
            Neg { dst, src } => Some(format!("{{{}{}}}", self.num(src, "x", exit), set_num(dst, "-x"))),
            AddI8N { dst, src, imm } | IncDec { dst, old: src, delta: imm } => Some(format!(
                "{{int32_t p_;if((r{src}&7u)==STAG_SMI&&!__builtin_add_overflow((int32_t)r{src},{},&p_)){{r{dst}=(uint32_t)p_;k{dst}=0u;}}else{{{}{}}}}}",
                i32::from(imm) * 8,
                self.num(src, "x", exit),
                set_num(dst, &format!("x+({imm})"))
            )),
            BitAnd { dst, a, b } => int(dst, a, Some(b), "js_to_i32(x)&js_to_i32(y)"),
            BitOr { dst, a, b } => int(dst, a, Some(b), "js_to_i32(x)|js_to_i32(y)"),
            BitXor { dst, a, b } => int(dst, a, Some(b), "js_to_i32(x)^js_to_i32(y)"),
            BitAndI8N { dst, src, imm } => int(dst, src, None, &format!("js_to_i32(x)&({imm})")),
            ShrI8 { dst, src, imm } => int(dst, src, None, &format!("js_to_i32(x)>>{}", imm & 31)),
            Not { dst, src } => Some(set_bool(dst, &format!("!tn_truthy(vm,cage,r{src},d{src})"))),
            Lt { dst, a, b } => Some(format!("{{{}{}}}", test("lt", a, b), set_bool(dst, "c_"))),
            Le { dst, a, b } => Some(format!("{{{}{}}}", test("le", a, b), set_bool(dst, "c_"))),
            Gt { dst, a, b } => Some(format!("{{{}{}}}", test("gt", a, b), set_bool(dst, "c_"))),
            Ge { dst, a, b } => Some(format!("{{{}{}}}", test("ge", a, b), set_bool(dst, "c_"))),
            Eq { dst, a, b } => Some(format!("{{{}{}}}", same(0, a, b), set_bool(dst, "c_"))),
            Neq { dst, a, b } => Some(format!("{{{}{}}}", same(0, a, b), set_bool(dst, "!c_"))),
            StrictEq { dst, a, b } => Some(format!("{{{}{}}}", same(1, a, b), set_bool(dst, "c_"))),
            StrictNeq { dst, a, b } => Some(format!("{{{}{}}}", same(1, a, b), set_bool(dst, "!c_"))),
            Jmp { target } | Jmp32 { target } => Some(self.jump(out, pc, target)),
            JTrue { cond, target } => Some(format!("if(tn_truthy(vm,cage,r{cond},d{cond})){}", self.jump(out, pc, target))),
            JFalse { cond, target } => Some(format!("if(!tn_truthy(vm,cage,r{cond},d{cond})){}", self.jump(out, pc, target))),
            JNullish { cond, target } => Some(format!("if(r{cond}==SV_NULL||r{cond}==SV_UNDEFINED){}", self.jump(out, pc, target))),
            JNotNullish { cond, target } => Some(format!("if(r{cond}!=SV_NULL&&r{cond}!=SV_UNDEFINED){}", self.jump(out, pc, target))),
            JLess { a, b, target } | JLessN { a, b, target } => Some(format!("{{{}if(c_){}}}", test("lt", a, b), self.jump(out, pc, target))),
            JLeN { a, b, target } => Some(format!("{{{}if(c_){}}}", test("le", a, b), self.jump(out, pc, target))),
            JStrictEq { a, b, target } => Some(format!("{{{}if(c_){}}}", same(1, a, b), self.jump(out, pc, target))),
            JStrictNeq { a, b, target } => Some(format!("{{{}if(!c_){}}}", same(1, a, b), self.jump(out, pc, target))),
            IncAndJLessN { ra, rb, target } => Some(format!(
                "{{int64_t p_=(int64_t)ty_int(r{ra})+1;if((r{ra}&7u)!=STAG_SMI||(r{rb}&7u)!=STAG_SMI||!ty_smi(p_,&r{ra})){exit}k{ra}=0u;if(p_<(int64_t)ty_int(r{rb})){}}}",
                self.jump(out, pc, target)
            )),
            JTypeOf { src, tag, target } => Some(format!("if(inline_typeof_matches(vm,cage,tn_reg(vm,cage,r{src},d{src}),{tag}u)){}", self.jump(out, pc, target))),
            GetLength { dst, obj } => Some(format!("if(__builtin_expect(!ty_get_length(cage,r{obj},&r{dst}),0)){exit}k{dst}=0u;")),
            GetByVal { dst, obj, key } => Some(format!("if(__builtin_expect(!ty_get_index(cage,r{obj},r{key},&r{dst}),0)){exit}r{dst}=tn_slot(r{dst});k{dst}=0u;")),
            GetGlobalById { dst, atom, .. } => {
                if let Some((v, classes)) = self.checked_global(pos, dst, atom) {
                    out.body.classes |= classes;
                    return constant(dst, v);
                }
                out.body.globals.insert(atom);
                if let Some(v) = self.name(atom).and_then(|g| self.plan.consts.get(g)) {
                    return constant(dst, format!("{v}u"));
                }
                let k = *self.plan.gidx.get(&atom)?;
                Some(format!("{{uint32_t x_=ty_gc[{k}]?rd_u32(cage+ty_gc[{k}]+ty_go[{k}]):SV_EMPTY;if(__builtin_expect(x_==SV_EMPTY,0)){exit}r{dst}=x_;k{dst}=0u;}}"))
            }
            PutGlobalById { val, atom, .. } => {
                let nm = self.name(atom)?;
                // `Math` is checked once at entry, so typed code must not replace it.
                if nm == b"Math" || self.plan.consts.contains_key(nm) || self.plan.gfuns.contains_key(nm) || self.plan.classes.iter().any(|c| c.path[0] == atom) {
                    return None;
                }
                let k = *self.plan.gidx.get(&atom)?;
                out.body.globals.insert(atom);
                Some(format!("{{{}uint32_t g_=ty_gc[{k}];if(__builtin_expect(!g_,0)){exit}{}}}", self.boxed(val, exit), Self::store("g_", &format!("g_+ty_go[{k}]"), &format!("r{val}"))))
            }
            GetById { dst, obj, atom, .. } => self.get(out, sites, pos, dst, obj, atom, exit),
            PutById { obj, val, atom, .. } => self.put(out, pos, obj, val, atom, exit),
            CallProp0 { dst, obj, atom, .. } => prop(out, dst, obj, atom, &[]),
            CallProp1 { dst, obj, a0, atom, .. } => prop(out, dst, obj, atom, &[a0]),
            CallProp2 { dst, obj, a0, a1, atom, .. } => prop(out, dst, obj, atom, &[a0, a1]),
            CallThis0 { dst, callee, this_r } => method(callee, this_r).and_then(|(at, n)| self.call_method(out, at, pos, dst, this_r, n, &[], exit)),
            CallThis1 { dst, callee, this_r, a0 } => method(callee, this_r).and_then(|(at, n)| self.call_method(out, at, pos, dst, this_r, n, &[a0], exit)),
            CallThis2 { dst, callee, this_r, a0, a1 } => method(callee, this_r).and_then(|(at, n)| self.call_method(out, at, pos, dst, this_r, n, &[a0, a1], exit)),
            Call { dst, base, argc } => method(base, base + 1).and_then(|(at, n)| {
                let args: Vec<u8> = (0..argc).map(|k| base + 2 + k).collect();
                self.call_method(out, at, pos, dst, base + 1, n, &args, exit)
            }),
            Construct { dst, base, argc } => {
                let (c, new, cost) = self.construct(out, sites, pos, base, argc, exit)?;
                // @ref LLP 0004#budget-refill-and-backing-storage — refill before allocation
                Some(format!(
                    "{{uint32_t o_;if(__builtin_expect(budget<={cost}u,0)){{uint32_t n_=ibex_aot_refill_fuel(vm,budget,{cost}u);if(n_)budget=n_;if(budget<={cost}u){{ty_cur->misses--;{exit}}}}}{new}budget-={cost}u;r{dst}=o_;k{dst}={}u;}}",
                    c + 1
                ))
            }
            Ret(r) if self.plan.num[&self.fa.fn_id].ret => Some(format!("{{{}return tn_ret(x,budget);}}", self.num(r, "x", exit))),
            Ret(r) => Some(format!("{}return (TyRet){{r{r},0u,budget,k{r}}};", self.boxed(r, exit))),
            RetUndef if !self.plan.num[&self.fa.fn_id].ret => Some("return (TyRet){SV_UNDEFINED,0u,budget,0u};".into()),
            _ => None,
        }
    }
}

fn pick_slot(obj: u8, slots: &[(usize, usize)]) -> String {
    let last = slots.last().unwrap().1;
    slots.iter().filter(|s| s.1 != last).map(|(c, s)| format!("k{obj}=={}u?{s}u:", c + 1)).collect::<String>() + &format!("{last}u")
}

/// Does some path go around the instruction at `pos`? Only such an instruction may always leave.
fn skippable(fa: &FuncAnalysis, pos: usize) -> bool {
    let pc = fa.insts[pos].pc;
    fa.insts[..pos].iter().any(|i| !matches!(i.op, Jmp { .. } | Jmp32 { .. }) && i.op.jump_target().is_some_and(|t| t > pc))
        || fa.insts[..pos].iter().any(|i| matches!(i.op, Ret(_) | RetUndef))
}

impl Plan<'_, '_> {
    fn num_body(&self, all: &[Option<FuncAnalysis>], id: u32, sites: &mut Sites) -> Option<Body> {
        let fa = all[id as usize].as_ref()?;
        let cx = Cx { plan: self, all, fa, tag: "P".into(), new: None, building: 0 };
        let nf = &self.num[&id];
        let mut out = Out::default();
        let mut decls = ["    (void)tv;(void)tk; uint32_t st_;\n"; 2].map(str::to_owned);
        let headers = crate::emit::loop_headers(fa);
        let again = headers.iter().fold(crate::analyze::RegSet::EMPTY, |m, &h| m.union(fa.live_in_at_pc(h)));
        let mut code = String::new();
        let mut params = String::from(",uint32_t tv,uint32_t tk");
        for (k, &num) in nf.params.iter().enumerate() {
            let _ = if num { write!(params, ",double b{k}") } else { write!(params, ",uint32_t a{k},uint32_t t{k}") };
        }
        for r in 0..fa.meta.num_regs {
            let _ = match nf.params.get(usize::from(r)) {
                Some(true) => writeln!(decls[0], "    uint32_t r{r}=SV_DBL,k{r}=0u; double d{r}=b{r};"),
                Some(false) => writeln!(decls[0], "    uint32_t r{r}=tn_slot(a{r}),k{r}=t{r}; double d{r}=0.0;"),
                None => writeln!(decls[0], "    uint32_t r{r}=SV_UNDEFINED,k{r}=0u; double d{r}=0.0;"),
            };
            let _ = writeln!(decls[1], "    uint32_t r{r}=SV_UNDEFINED,k{r}=0u; double d{r}=0.0;{}", if again.contains(r as u8) { format!(" tn_load(regs[{r}],&r{r},&d{r});") } else { String::new() });
        }
        let _ = writeln!(decls[1], "    switch(at){{{}default:__builtin_unreachable();}}", headers.iter().map(|h| format!("case {h}u:goto P{h};")).collect::<String>());
        for (pos, i) in fa.insts.iter().enumerate() {
            if fa.label_pcs.contains(&i.pc) {
                let _ = writeln!(code, "P{}: ;", i.pc);
            }
            let line = match cx.op(&mut out, sites, pos) {
                Some(line) => line,
                None if skippable(fa, pos) => cx.exit(&mut out, i.pc),
                None => return None,
            };
            let _ = writeln!(code, "    {line}");
        }
        code.push_str("    return (TyRet){SV_UNDEFINED,0u,budget,0u};\n");
        for pc in std::mem::take(&mut out.deopts) {
            if code.contains(&format!("goto D{pc};")) {
                out.body.exits.insert(pc);
                let save = cx.leave(&mut out, fa.live_in_at_pc(pc));
                let _ = writeln!(code, "D{pc}: tn_exit(vm,fp,budget,vm->funcs[{id}].code+{pc}); st_=1u; {save}");
            }
        }
        for (k, live) in out.saves.iter().enumerate() {
            let regs: String = (0..fa.meta.num_regs as u8).map(|r| if live.contains(&r) { format!("TN_W({r})") } else { format!("TN_U({r})") }).collect();
            let _ = writeln!(code, "F{k}: {regs}return (TyRet){{0u,st_,budget,0u}};");
        }
        let mut body = out.body;
        body.code = code + "}\n";
        (out.num.sig, out.num.decls) = (params, decls);
        body.num = Some(out.num);
        Some(body)
    }

    /// Bodies for the functions that compute with doubles, the functions they call and the ones
    /// that call them, as far as each of them has a body.
    pub(crate) fn num_bodies(&mut self, all: &[Option<FuncAnalysis>], types: &Types<'_>, sites: &mut Sites, usable: impl Fn(&FuncAnalysis) -> bool) -> BTreeMap<u32, Body> {
        let mut owners: BTreeMap<u32, usize> = BTreeMap::new();
        for class in &self.classes {
            for m in class.methods.values() {
                *owners.entry(m.1).or_default() += 1;
            }
        }
        let ok = |id: u32| owners.get(&id) == Some(&1) && all.get(id as usize).and_then(Option::as_ref).is_some_and(|fa| basic(fa, false, false) && usable(fa));
        let mut ids: BTreeSet<u32> = types.doubles.iter().copied().filter(|&id| ok(id)).collect();
        while let Some(more) = types.calls.iter().find_map(|&(a, b)| match (ids.contains(&a), ids.contains(&b)) {
            (true, false) if ok(b) => Some(b),
            (false, true) if ok(a) => Some(a),
            _ => None,
        }) {
            ids.insert(more);
        }
        self.cyclic.clear();
        loop {
            self.num = ids
                .iter()
                .map(|&id| {
                    let np = usize::from(all[id as usize].as_ref().unwrap().meta.num_params);
                    (id, NumFn { params: (0..np).map(|k| types.num_param(id, k)).collect(), ret: types.num_ret(id) })
                })
                .collect();
            *sites = Sites::default();
            let bodies: BTreeMap<u32, Body> = ids.iter().filter_map(|&id| Some((id, self.num_body(all, id, sites)?))).collect();
            let reach = |from: Vec<u32>| {
                let (mut seen, mut todo) = (BTreeSet::new(), from);
                while let Some(f) = todo.pop() {
                    if seen.insert(f) {
                        todo.extend(bodies.get(&f).into_iter().flat_map(|b| &b.callees));
                    }
                }
                seen
            };
            // Only what a function with a loop can reach is ever entered.
            let live: BTreeSet<u32> = reach(bodies.keys().copied().filter(|&id| all[id as usize].as_ref().unwrap().has_loops).collect())
                .into_iter().filter(|id| bodies.contains_key(id)).collect();
            let cyclic: BTreeSet<u32> = live.iter().copied().filter(|&id| live.len() > 60 || reach(bodies[&id].callees.iter().copied().collect()).contains(&id)).collect();
            if live.len() == ids.len() && cyclic == self.cyclic {
                return bodies;
            }
            (ids, self.cyclic) = (live, cyclic);
        }
    }

    /// The numbers `ty_enter` needs about forwarding constructors.
    pub(crate) fn forwarding(&self, all: &[Option<FuncAnalysis>]) -> Vec<u32> {
        self.classes.iter().map(|c| if c.init != c.ctor && all[c.ctor as usize].as_ref().is_some_and(|fa| forwards_to(self.view, fa).is_some()) { c.init } else { u32::MAX }).collect()
    }
}

const COMMON: &str = "VmState * __restrict vm, uint8_t * __restrict cage, CallFrame *fp, uint64_t *regs, uint32_t budget";

/// C declaration of the body of `id`.
pub(crate) fn proto(id: u32, body: &Body, small: bool) -> String {
    let num = body.num.as_ref().unwrap();
    let link = if small { "IBEX_ALWAYS_INLINE" } else { "TY_FASTCC" };
    format!("{link} TyRet tn_{id}({COMMON}{})", num.sig)
}

/// The body of `id`, and for a root a second copy that starts at a loop header.
pub(crate) fn define(id: u32, body: &Body, small: bool, root: bool) -> String {
    let num = body.num.as_ref().unwrap();
    let mut c = format!("{} {{\n{}{}", proto(id, body, small), num.decls[0], body.code);
    if root {
        let _ = write!(c, "TY_FASTCC TyRet tnl_{id}({COMMON},uint32_t tv,uint32_t tk,uint32_t at) {{\n{}{}", num.decls[1], body.code);
    }
    c
}

/// The copy of ordinary code asks at each backedge whether the typed body may take the loop back.
/// A fresh slice there counts as a refill of the function's own loop.
pub(crate) fn loop_back(copy: &str, prefix: &str, id: u32) -> String {
    copy.replace(
        &format!("return {prefix}_loop_{id}(vm, fp, out_ret);"),
        &format!("if (TY_HOT(vm->funcs[{id}u])) return TY_LOOPED; if (budget == vm->fuel_slice_granted) ty_refill(&vm->funcs[{id}u]);"),
    )
}

/// C entry of root `id`, the counterpart of `ty_try_<id>` for the other bodies.
pub(crate) fn entry(plan: &Plan<'_, '_>, id: u32, args: u32, class: usize) -> String {
    let nf = &plan.num[&id];
    let (mut load, mut pass) = (String::new(), String::new());
    for (k, &num) in nf.params.iter().enumerate() {
        let _ = write!(load, "    uint32_t a{k}; double d{k}; tn_load(fp->regs[{k}],&a{k},&d{k});");
        if num {
            let _ = writeln!(load, "double b{k}; if(!tn_num(cage,a{k},d{k},&b{k}))return INT32_MIN;");
            let _ = write!(pass, ",b{k}");
        } else {
            let _ = writeln!(load, "if(a{k}==SV_DBL)return INT32_MIN;");
            let _ = write!(pass, ",a{k},0u");
        }
    }
    let ret = if nf.ret { "f64_to_u64(tn_retval(t))" } else { "unpack_sv(vm->cage_base,t.v)" };
    let at = format!("tnl_{id}(vm,cage,fp,fp->regs,vm->fuel_budget_left,tv,tk,(uint32_t)(vm->cur_ip-vm->funcs[{id}].code))");
    [("try", load, format!("tn_{id}(vm,cage,fp,fp->regs,vm->fuel_budget_left,tv,tk{pass})")), ("again", String::new(), at)].map(|(kind, load, call)| format!(
        "static int32_t ty_{kind}_{id}(VmState *vm, CallFrame *fp, uint64_t *out_ret) {{
    uint32_t tv;
    if(!ty_fast(vm,fp,ty_dep_{id},TY_DEPS_{id},0)||!tn_args_ready(vm,{args}u)||!pack_sv_noalloc(fp->this_val,&tv))return INT32_MIN;
    uint8_t *cage=vm->cage_base; (void)cage;
    uint32_t tk=tn_learn(vm,tv,{}u); if(!tk)return INT32_MIN;
{load}    TyRet t={call};
    if(!t.st){{vm->fuel_budget_left=t.b;*out_ret={ret};return DISPATCH_OK;}}
    return t.st==2u?vm->status:TY_EXIT;
}}\n",
        1u32 << class
    )).concat()
}

pub(crate) fn args_of(body: &Body) -> u32 {
    body.num.as_ref().map_or(0, |n| n.args)
}
