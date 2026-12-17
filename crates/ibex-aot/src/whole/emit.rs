//! C code of one [`Group`]: registers become C locals in the form their proven type allows, and
//! only what the types leave open is checked.
//!
//! Every register has a C local per form: `i` int64_t, `d` double, `b` 0 or 1, `s` heap slot.
//! The form in use follows from the type, so it can change from block to block; edges convert.

use super::heap::{Kind, LOCAL};
use super::plan::{Group, Plan, Step, Target};
use super::types::*;
use crate::analyze::DecodedOp::{self, *};
use crate::analyze::op_use_def;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Form {
    Int,
    Dbl,
    Bool,
    Slot,
    /// Property of the object in a register, not looked up: a method about to be called.
    Method(u8, u32),
    /// Builtin global, not looked up.
    Builtin(u32),
}
use Form::*;
#[path = "cells.rs"]
mod cells;
use cells::Action;

pub(crate) fn form(t: &Type) -> Form {
    let usual = t.bits & !t.rare;
    let bits = if usual == 0 { t.bits } else { usual };
    if !t.objs.is_empty() || bits == 0 || bits & !(NUM | BOOL) != 0 {
        Slot
    } else if bits == INT {
        Int
    } else if bits & BOOL == 0 {
        Dbl
    } else if bits & NUM == 0 {
        Bool
    } else {
        Slot
    }
}

/// Tables the emitted code refers to, shared by all functions.
#[derive(Default)]
pub(crate) struct Tables {
    pub(super) graph: Option<u32>,
    pub(super) forward: super::forward::Forward,
    pub(super) reuse: super::reuse::Reuse,
    pub(super) copies: super::copies::Copies,
    /// Object -> handle index.
    pub(crate) handles: BTreeMap<u32, usize>,
    pub(crate) names: BTreeMap<u32, usize>,
    pub(crate) globals: BTreeMap<u32, usize>,
    /// Class -> index of its shape list.
    pub(crate) shapes: BTreeMap<usize, usize>,
    /// Number of inline property caches.
    pub(crate) caches: usize,
}

impl Tables {
    fn at<K: Ord>(m: &mut BTreeMap<K, usize>, k: K) -> usize {
        let n = m.len();
        *m.entry(k).or_insert(n)
    }
}

/// A single grant covers an acyclic call tree until the next backward jump.
pub(super) const MAX_BATCH: usize = 128;

#[derive(Default, Clone)]
pub(crate) struct Body {
    pub(super) graph_call: bool,
    pub(crate) code: String,
    /// It can stop before it returns.
    pub(crate) fails: bool,
    /// An instruction that usually runs has no compiled form.
    pub(crate) bad: Option<String>,
    pub(crate) callees: BTreeSet<usize>,
    /// Number of calls of each.
    pub(crate) calls: BTreeMap<usize, usize>,
    pub(crate) forwarded: usize,
    pub(crate) handles: BTreeSet<u32>,
    pub(crate) globals: BTreeSet<u32>,
    pub(crate) strings: BTreeSet<u32>,
    /// Reads an external mutable object or can publish one outside its caller.
    pub(crate) shared: bool,
    pub(crate) allocates: bool,
    /// Maximum inlined calls between two backwards bytecode jumps.
    pub(crate) batch: Option<usize>,
}

pub(crate) struct Emit<'p, 'a> {
    pub(crate) p: &'p mut Plan<'a>,
    pub(crate) tables: &'p mut Tables,
    /// What earlier rounds found out about each group.
    pub(crate) known: &'p [Body],
    pub(crate) recursive: &'p BTreeSet<usize>,
    pub(crate) g: usize,
    pub(crate) b: Body,
    pub(crate) forms: Vec<Form>,
    pub(crate) pc: usize,
    pub(crate) idx: usize,
    pub(super) view: Option<super::views::View>,
    used: bool,
    fallthrough: bool,
    stops: BTreeMap<usize, Vec<Form>>,
    /// The current instruction took effect; stopping now must go on after it, with this result.
    after: Option<(u8, String)>,
}

type Res<T> = Result<T, String>;

impl<'p, 'a> Emit<'p, 'a> {
    pub(crate) fn new(p: &'p mut Plan<'a>, tables: &'p mut Tables, known: &'p [Body], recursive: &'p BTreeSet<usize>, g: usize) -> Self {
        Self { p, tables, known, recursive, g, b: Body::default(), forms: Vec::new(), pc: 0, idx: 0, used: false, view: None, fallthrough: false, stops: BTreeMap::new(), after: None }
    }

    fn group(&self) -> &Group {
        &self.p.groups[self.g]
    }

    pub(crate) fn ty(&self, t: Ty) -> Type {
        self.p.s.types.get(t).clone()
    }

    /// Type of register r before the current instruction.
    fn reg(&self, r: u8) -> Type {
        self.ty(self.group().facts.before[self.idx][r as usize])
    }

    pub(crate) fn line(&mut self, s: impl AsRef<str>) {
        self.b.code.push_str(s.as_ref());
    }

    /// Jump that gives the current instruction to the interpreter.
    pub(crate) fn stop(&mut self) -> String {
        self.b.fails = true;
        if let Some((dst, value)) = &self.after {
            let funcs = self.p.s.funcs.clone();
            let f = &funcs[self.group().key.fn_id as usize].fa;
            let mut live = f.live_after[self.idx];
            live.remove(*dst);
            let regs = self.frame(&self.forms, &live);
            return format!("{{uint64_t *g_=wh_push({}u,{}u,{}u,0u,0u,0u);{regs}g_[{dst}]={value};{}}}", f.fn_id, f.meta.num_regs, self.pc + f.insts[self.idx].len, self.failure(self.g));
        }
        if self.fallthrough {
            let funcs = self.p.s.funcs.clone();
            let f = &funcs[self.group().key.fn_id as usize].fa;
            let regs = self.frame(&self.forms, &f.live_in[self.idx]);
            return format!("{{uint64_t *g_=wh_push({}u,{}u,{}u,0u,0u,0u);{regs}{}}}", f.fn_id, f.meta.num_regs, self.pc, self.failure(self.g));
        }
        self.used = true;
        format!("goto D{};", self.pc)
    }

    pub(crate) fn check(&mut self, bad: &str) {
        let s = self.stop();
        self.line(format!("if(WH_RARE({bad})){s}"));
    }

    // ---- forms ---------------------------------------------------------------------------

    pub(crate) fn int(&mut self, r: u8) -> String {
        match self.forms[r as usize] {
            Int => format!("i{r}"),
            Bool => format!("(int64_t)b{r}"),
            _ => unreachable!("not an integer"),
        }
    }

    fn unbox_int(&mut self, s: &str, t: &Type) -> String {
        if t.bits == INT && t.lo >= SMI_LO && t.hi <= SMI_HI {
            return format!("(int64_t)wh_smi({s})");
        }
        let v = self.temp("int64_t");
        self.check(&format!("!wh_int(cage,{s},&{v})"));
        v
    }

    fn unbox_dbl(&mut self, s: &str, t: &Type) -> String {
        let v = self.temp("double");
        if t.bits & !NUM == 0 {
            self.line(format!("(void)wh_dbl(cage,{s},&{v});"));
        } else {
            self.check(&format!("!wh_dbl(cage,{s},&{v})"));
        }
        v
    }

    pub(crate) fn temp(&mut self, ty: &str) -> String {
        let n = self.b.code.len();
        self.line(format!("{ty} t{n};"));
        format!("t{n}")
    }

    /// Register r as a double.
    pub(crate) fn dbl(&mut self, r: u8) -> String {
        match self.forms[r as usize] {
            Int => format!("(double)i{r}"),
            Dbl => format!("d{r}"),
            Bool => format!("(double)b{r}"),
            _ => {
                let (t, s) = (self.reg(r), self.slot(r));
                self.unbox_dbl(&s, &t)
            }
        }
    }

    fn slot_of(&mut self, f: Form, r: u8, t: &Type) -> String {
        match f {
            Int if t.lo >= SMI_LO && t.hi <= SMI_HI => format!("wh_tag(i{r})"),
            Int | Dbl => {
                let v = self.temp("uint32_t");
                let (f, x) = if f == Int { ("wh_of_int", "i") } else { ("wh_of_dbl", "d") };
                self.line(format!("{v}={f}({x}{r});"));
                self.check(&format!("!{v}"));
                v
            }
            Bool => format!("wh_of_bool(b{r})"),
            Slot => format!("s{r}"),
            Method(..) | Builtin(_) => {
                let v = self.temp("uint32_t");
                let e = self.boxed(f, r);
                self.line(format!("(void)pack_sv_noalloc({e},&{v});"));
                v
            }
        }
    }

    /// Register r, in form f, as the interpreter holds it.
    fn boxed(&self, f: Form, r: u8) -> String {
        match f {
            Int => format!("f64_to_u64((double)i{r})"),
            Dbl => format!("wh_dbits(d{r})"),
            Bool => format!("(b{r}?ETAG_BOOL|1u:ETAG_BOOL)"),
            Slot => format!("wh_val(cage,s{r})"),
            Method(o, n) => format!("ibex_aot_wh_step(wh_vm,{},wh_atoms[{}],0u)", self.boxed(self.forms[o as usize], o), self.tables.names[&n]),
            Builtin(n) => format!("ibex_aot_wh_step(wh_vm,PTAG_OBJECT|wh_vm->global_obj,wh_atoms[{}],0u)", self.tables.names[&n]),
        }
    }

    /// Register r as a heap slot.
    pub(crate) fn slot(&mut self, r: u8) -> String {
        let t = self.reg(r);
        self.slot_of(self.forms[r as usize], r, &t)
    }

    /// Register r as a 32-bit integer (`ToInt32`).
    fn wrap(&mut self, r: u8) -> Res<String> {
        let t = self.reg(r);
        Ok(match self.forms[r as usize] {
            Int => format!("(int32_t)i{r}"),
            Dbl => format!("wh_wrap(d{r})"),
            Bool => format!("b{r}"),
            Slot if t.bits & !(NUM | NULLISH | BOOL) == 0 && t.objs.is_empty() => {
                let v = self.temp("int32_t");
                let s = self.stop();
                let odd = if t.bits & (NULLISH | BOOL) != 0 { format!("if(s{r}==SV_NULL||s{r}==SV_UNDEFINED||s{r}==SV_FALSE){v}=0;else if(s{r}==SV_TRUE){v}=1;else ") } else { String::new() };
                self.line(format!("if(WH_LIKELY(wh_is_smi(s{r}))){v}=wh_smi(s{r});else {{double d_;{odd}if(wh_dbl(cage,s{r},&d_)){v}=wh_wrap(d_);else {s}}}"));
                v
            }
            _ => return Err("bits of a value".into()),
        })
    }

    /// Register r given to code that expects form `to` and type `want`.
    fn give(&mut self, r: u8, to: Form) -> String {
        let t = self.reg(r);
        self.convert(self.forms[r as usize], r, &t, to)
    }

    fn convert(&mut self, from: Form, r: u8, t: &Type, to: Form) -> String {
        match (from, to) {
            (_, Slot) => self.slot_of(from, r, t),
            (Int, Int) => format!("i{r}"),
            (Dbl, Dbl) => format!("d{r}"),
            (Bool, Bool) => format!("b{r}"),
            (Int, Dbl) => format!("(double)i{r}"),
            (Slot, Int) => self.unbox_int(&format!("s{r}"), t),
            (Slot, Dbl) => {
                let v = self.temp("double");
                self.check(&format!("!wh_dbl(cage,s{r},&{v})"));
                v
            }
            (Slot, Bool) => {
                if t.bits & !BOOL != 0 {
                    self.check(&format!("s{r}!=SV_TRUE&&s{r}!=SV_FALSE"));
                }
                format!("(s{r}==SV_TRUE)")
            }
            (Dbl, Int) => {
                self.check(&format!("!(d{r}>=-9007199254740992.0&&d{r}<=9007199254740992.0)||d{r}!=(double)(int64_t)d{r}||(d{r}==0.0&&signbit(d{r}))"));
                format!("(int64_t)d{r}")
            }
            _ => {
                self.check("1");
                "0".into()
            }
        }
    }

    fn literal(f: Form, t: &Type) -> Option<String> {
        if t.rare != 0 || !t.objs.is_empty() {
            return None;
        }
        Some(match (f, t.bits) {
            (Int, INT) if t.lo == t.hi => format!("INT64_C({})", t.lo),
            (Bool, TRUE) => "1".into(),
            (Bool, FALSE) => "0".into(),
            (Slot, NULL) => "SV_NULL".into(),
            (Slot, UNDEF) => "SV_UNDEFINED".into(),
            _ => return None,
        })
    }

    pub(crate) fn name_of(f: Form, r: u8) -> String {
        format!("{}{r}", match f { Int => 'i', Dbl => 'd', Bool => 'b', _ => 's' })
    }

    fn def_type(&self) -> Type {
        self.ty(self.group().facts.def[self.idx])
    }

    /// Define register r as the value `e` in form `f`.
    pub(crate) fn set(&mut self, r: u8, f: Form, e: &str) {
        let t = self.def_type();
        let want = form(&t);
        if let Some(l) = Self::literal(want, &t) {
            self.line(format!("{}={l};", Self::name_of(want, r)));
        } else if want == f {
            self.line(format!("{}={e};", Self::name_of(f, r)));
        } else {
            // Through a scratch register, which then converts as any other.
            let tmp = format!("{{{} {}={e};", match f { Int => "int64_t", Dbl => "double", Bool => "int", _ => "uint32_t" }, Self::name_of(f, 255));
            self.line(tmp);
            let v = self.convert(f, 255, &t, want);
            self.line(format!("{}={v};}}", Self::name_of(want, r)));
        }
        self.forms[r as usize] = want;
    }

    /// Define register r from the heap slot `e`.
    fn load(&mut self, r: u8, e: &str) {
        self.set(r, Slot, e);
    }

    // ---- the function --------------------------------------------------------------------

    pub(crate) fn signature(&self, g: usize) -> String {
        let x = &self.p.groups[g];
        let ret = match form(&self.ty(x.ret)) { Int => "WhI", Dbl => "WhD", _ => "WhS" };
        let args: String = x.args.iter().enumerate().map(|(k, &a)| {
            let f = form(&self.ty(a));
            format!(",{} a{k}", match f { Int => "int64_t", Dbl => "double", Bool => "int", _ => "uint32_t" })
        }).collect();
        let extra = if self.tables.copies.takes(g) { ",WhCopies *copies_" } else { "" };
        format!("{ret} wh_{g}(uint8_t * __restrict cage,uint32_t fuel,uint32_t self,int region{}{args}{extra})", if self.dynamic(g) { ",uint32_t clos" } else { "" })
    }

    /// The group's code runs for several closures, so each call says which.
    pub(crate) fn dynamic(&self, g: usize) -> bool {
        let c = &self.p.groups[g].clos;
        c.len() != 1 || !self.p.paths.contains_key(c.first().unwrap())
    }

    pub(crate) fn run(self) -> Body {
        self.run_with_cells(true)
    }

    fn run_with_cells(mut self, enabled: bool) -> Body {
        let funcs = self.p.s.funcs.clone();
        let f = &funcs[self.group().key.fn_id as usize];
        let n = f.fa.meta.num_regs as usize;
        let (id, np) = (f.fa.fn_id, usize::from(f.fa.meta.num_params));
        if n > 250 {
            return Body { bad: Some("too many registers".into()), ..Body::default() };
        }
        // Between backward jumps each call site runs at most once per
        // invocation. Include loops in callees: their backedges renew the
        // grant for the entire tree, including the caller's continuation.
        // @ref LLP 0004#budget-refill-and-backing-storage — bound the unchecked interval
        if !self.recursive.contains(&self.g) && !self.known[self.g].graph_call {
            self.b.batch = self.known[self.g].calls.iter().try_fold(self.known[self.g].forwarded, |sum, (&g, &sites)| {
                let cost = sum.saturating_add(sites.saturating_mul(1 + self.known[g].batch?));
                (cost <= MAX_BATCH).then_some(cost)
            });
        }
        let mut head = self.tables.copies.head(self.g).to_owned();
        head.push_str(&self.tables.reuse.head(self.g));
        let cells = self.cell_actions(f, enabled);
        if cells.contains(&Action::Begin) { head.push_str("int64_t carried_;"); }
        if self.b.batch.is_some() {
            self.view = super::views::View::find(self.p, self.known, self.g);
            if let Some(view) = &self.view {
                head.push_str(&view.head());
            }
        }
        for r in 0..n {
            let _ = write!(head, "int64_t i{r}=0;double d{r}=0;int b{r}=0;uint32_t s{r}=SV_UNDEFINED;");
        }
        let args = self.group().args.clone();
        for (k, &a) in args.iter().enumerate().take(np) {
            let _ = write!(head, "{}=a{k};", Self::name_of(form(&self.ty(a)), k as u8));
        }
        self.forms = (0..n).map(|r| args.get(r).filter(|_| r < np).map_or(Slot, |&a| form(&self.ty(a)))).collect();
        if self.recursive.contains(&self.g) {
            self.b.fails = true;
            let _ = write!(head, "if(WH_RARE(!wh_depth))goto D0;");
            self.stops.insert(0, self.forms.clone());
        }
        let mut falls = true;
        for (b, block) in f.cfg.blocks.iter().enumerate() {
            let entry = self.group().facts.entry[b].clone();
            if entry.is_empty() {
                falls = false;
                continue;
            }
            self.idx = block.start;
            let want: Vec<Form> = entry.iter().map(|&t| form(&self.ty(t))).collect();
            if falls {
                self.pc = f.fa.insts[block.start].pc;
                // A failed conversion still has the predecessor's representations.
                // A jump to the same PC already has the destination representations.
                self.fallthrough = true;
                self.edge(f, b, &want);
                self.fallthrough = false;
            }
            self.forms = want;
            let _ = writeln!(self.b.code, "\nP{b}:;");
            falls = true;
            for (i, &cell) in cells.iter().enumerate().take(block.end).skip(block.start) {
                if self.group().facts.before[i].is_empty() {
                    falls = false;
                    break;
                }
                (self.idx, self.pc, self.used) = (i, f.fa.insts[i].pc, false);
                let forms = self.forms.clone();
                let op = f.fa.insts[i].op;
                let _ = write!(self.b.code, "\n  /*{}*/{{", self.pc);
                self.forward_label();
                let start = self.b.code.len();
                if let Err(why) = self.inst(f, op, cell) {
                    self.b.code.truncate(start);
                    // An instruction that never completes throws.
                    let throws = self.group().facts.def[i] == NEVER && !op_use_def(op, f.fa.meta.num_regs).1.is_empty();
                    if !throws && !crate::typed_emit::cold(&f.fa, i) && self.b.bad.is_none() {
                        self.b.bad = Some(format!("{} at {}: {why}", self.p.s.fn_name(id), self.pc));
                    }
                    let s = self.stop();
                    self.line(s);
                    // Nothing after it runs; keep the forms right for code that is still emitted.
                    for r in op_use_def(op, f.fa.meta.num_regs).1.iter() {
                        self.forms[r as usize] = form(&self.def_type());
                    }
                }
                self.line("}");
                if self.used {
                    // A side exit would observe a stale captured variable.
                    if matches!(cell, Action::Pure | Action::Read | Action::Update) {
                        return Emit::new(self.p, self.tables, self.known, self.recursive, self.g).run_with_cells(false);
                    }
                    self.stops.insert(self.pc, forms);
                }
                if super::cfg::ends_flow(op) {
                    falls = false;
                } else if self.group().facts.def[i] == NEVER && !op_use_def(op, f.fa.meta.num_regs).1.is_empty() {
                    // It never completes.
                    self.pc = f.fa.insts[i].pc;
                    falls = false;
                    break;
                }
            }
        }
        // Give-up code: the frame as the interpreter expects it.
        let mut tail = String::new();
        let fail = if self.b.fails { self.failure(self.g) } else { String::new() };
        for (pc, forms) in std::mem::take(&mut self.stops) {
            let idx = f.fa.pc_to_idx[&pc];
            let _ = write!(tail, "\n  D{pc}:{{uint64_t *g_=wh_push({id}u,{n}u,{pc}u,0u,0u,0u);{}}}{fail}", { self.forms.clone_from(&forms); self.frame(&forms, &f.fa.live_in[idx]) });
        }
        let sig = self.signature(self.g);
        self.b.code = format!("{sig} {{\n  (void)self;{head}{}\n{tail}\n}}\n", self.b.code);
        self.b
    }

    /// Statements that store the live registers to the interpreter frame `g_`.
    fn frame(&self, forms: &[Form], live: &crate::analyze::RegSet) -> String {
        live.iter().map(|r| format!("g_[{r}]={};", self.boxed(forms[r as usize], r))).collect()
    }

    pub(crate) fn failure(&self, g: usize) -> String {
        match form(&self.ty(self.p.groups[g].ret)) {
            Int => "return (WhI){0,1u,fuel};".into(),
            Dbl => "return (WhD){0.0,1u,fuel};".into(),
            _ => "return (WhS){0u,1u,fuel};".into(),
        }
    }

    /// Convert registers live into block `to` to the forms it expects.
    fn edge(&mut self, f: &super::solve::Func, to: usize, want: &[Form]) {
        let live = f.fa.live_in[f.cfg.blocks[to].start];
        let entry = self.group().facts.entry[to].clone();
        for r in live.iter() {
            let (have, want) = (self.forms[r as usize], want[r as usize]);
            if have != want {
                let t = self.ty(entry[r as usize]);
                let v = self.convert(have, r, &t, want);
                self.line(format!("{}={v};", Self::name_of(want, r)));
            }
        }
    }

    /// `goto` the block of the instruction at `target`, charging fuel when it goes back.
    fn jump(&mut self, f: &super::solve::Func, target: usize) -> String {
        let to = f.cfg.at[&f.fa.pc_to_idx[&target]];
        if self.group().facts.entry[to].is_empty() {
            return self.stop();
        }
        let want: Vec<Form> = self.group().facts.entry[to].clone().iter().map(|&t| form(&self.ty(t))).collect();
        let keep = std::mem::take(&mut self.b.code);
        self.b.code = " ".repeat(keep.len());
        self.edge(f, to, &want);
        let conv = self.b.code.split_off(keep.len());
        self.b.code = keep;
        // Fuel follows bytecode offsets. A loop with its test at the bottom
        // can have a forward edge in reverse postorder that jumps backwards.
        let fuel = if target <= self.pc { self.fuel(target, &want) } else { String::new() };
        format!("{conv}{fuel}goto P{to};")
    }

    /// Charge a jump back to `target`, or let the interpreter go on from there.
    fn fuel(&mut self, target: usize, forms: &[Form]) -> String {
        self.b.fails = true;
        self.stops.insert(target, forms.to_vec());
        let need = 1 + MAX_BATCH;
        format!("if(WH_RARE(fuel<={need}u)&&!wh_refuel(&fuel,{need}u))goto D{target};fuel--;")
    }

    /// Whether an edge of the branch at the current instruction is ever taken.
    fn branch(&mut self, f: &super::solve::Func, cond: &str, target: usize) {
        let j = self.jump(f, target);
        self.line(format!("if({cond}){{{j}}}"));
    }

    // ---- objects -------------------------------------------------------------------------

    /// Check that register r holds an object, when its type leaves that open.
    pub(crate) fn object(&mut self, r: u8) -> Res<Type> {
        let t = self.reg(r);
        if t.objs.is_empty() {
            return Err(format!("no known object: {}", self.p.s.show(self.group().facts.before[self.idx][r as usize])));
        }
        if t.bits & UNK != 0 {
            return Err("unknown object".into());
        }
        if t.bits != 0 {
            // Every object, and nothing else, has tag 0.
            self.check(&format!("s{r}&7u"));
        }
        Ok(t)
    }

    pub(crate) fn handle(&mut self, o: u32) -> Res<String> {
        if o == 0 {
            return Ok("wh_vm->global_obj".into());
        }
        let mut x = o;
        while x != 0 {
            self.b.handles.insert(x);
            let Some((up, _)) = self.p.paths.get(&x) else { return Err(format!("no path to {}", self.p.s.obj_name(x))) };
            x = *up;
        }
        Ok(format!("WH_H({})", Tables::at(&mut self.tables.handles, o)))
    }

    /// C expression choosing between `vals` of the classes the object in register r can have.
    pub(crate) fn pick(&mut self, r: u8, vals: &BTreeMap<usize, String>) -> Res<String> {
        let first = vals.values().next().cloned().ok_or("no class")?;
        if vals.values().all(|v| *v == first) {
            return Ok(first);
        }
        let mut e = String::new();
        let n = vals.len();
        for (i, (&c, v)) in vals.iter().enumerate() {
            if i + 1 == n {
                let _ = write!(e, "{v}");
            } else {
                let h = self.handle(self.p.classes[c].proto)?;
                let _ = write!(e, "WH_PROTO(s{r})=={h}?{v}:");
            }
        }
        Ok(format!("({e})"))
    }

    /// Slot of field `n` in the object in register r, `None` when it is not always in one.
    fn field(&mut self, r: u8, t: &Type, n: u32) -> Res<Option<String>> {
        let mut vals = BTreeMap::new();
        for &o in &t.objs {
            let (Some(c), Some(k)) = (self.p.class(o), self.p.slot(o, n)) else { return Ok(None) };
            // An object under construction has only the fields it got so far.
            if o & LOCAL != 0 && !self.group().facts.present.contains(&self.idx) {
                return Ok(None);
            }
            vals.insert(c, format!("{k}u"));
        }
        self.pick(r, &vals).map(Some)
    }

    fn cache(&mut self) -> usize {
        self.tables.caches += 1;
        self.tables.caches - 1
    }

    pub(crate) fn name_index(&mut self, n: u32) -> usize {
        Tables::at(&mut self.tables.names, n)
    }

    fn global(&mut self, n: u32) -> String {
        self.b.globals.insert(n);
        self.name_index(n);
        format!("wh_ga[{}]", Tables::at(&mut self.tables.globals, n))
    }

    fn is_array(&self, t: &Type) -> bool {
        !t.objs.is_empty() && t.objs.iter().all(|&o| matches!(self.p.s.objs[(o & !LOCAL) as usize].kind, Kind::Array | Kind::Args))
    }

    /// `dst = obj.n`
    fn get(&mut self, dst: u8, obj: u8, n: u32) -> Res<()> {
        let d = self.def_type();
        let t = self.reg(obj);
        // A value proven to be one constant needs no load, only that there is an object.
        if self.p.s.name(n) == "length" {
            if self.is_array(&t) {
                self.object(obj)?;
                self.set(dst, Int, &format!("(int64_t)rd_u32(cage+s{obj}+4u)"));
                return Ok(());
            }
            if t.bits == STR && t.objs.is_empty() {
                self.set(dst, Int, &format!("(int64_t)rd_u32(cage+(s{obj}&~7u)+4u)"));
                return Ok(());
            }
        }
        if matches!(self.forms[obj as usize], Method(..) | Builtin(_)) || t.objs.iter().all(|&o| matches!(self.p.s.objs[(o & !LOCAL) as usize].kind, Kind::Native(_))) && t.bits == 0 {
            self.name_index(n);
            self.forms[dst as usize] = Method(obj, n);
            return if dst == obj { Err("member of a builtin".into()) } else { Ok(()) };
        }
        let t = self.object(obj)?;
        if d.bits == 0 && !d.objs.is_empty() && d.objs.iter().all(|&o| matches!(self.p.s.objs[(o & !LOCAL) as usize].kind, Kind::Native(_))) && dst != obj {
            self.name_index(n);
            self.forms[dst as usize] = Method(obj, n);
            return Ok(());
        }
        if Self::literal(form(&d), &d).is_some() {
            self.set(dst, form(&d), "0");
            return Ok(());
        }
        if let Some(k) = self.field(obj, &t, n)? {
            self.load(dst, &format!("WH_GET(s{obj},{k})"));
            return Ok(());
        }
        // A singleton can have several names, e.g. a constructor also stored on
        // a subclass. The handle path need not be the path used by this read.
        if let [o] = t.objs[..]
            && o & LOCAL == 0
            && let ([x], 0) = (&d.objs[..], d.bits)
            && self.p.paths.contains_key(x)
            && self.p.s.objs[o as usize].single
            && let Some((ty, _)) = self.p.s.objs[o as usize].props.get(&n).and_then(super::heap::Prop::settled)
            && self.p.s.types.get(ty).objs == [*x]
            && self.p.s.types.get(ty).bits == 0
        {
            self.b.shared |= !matches!(self.p.s.objs[*x as usize].kind, Kind::Closure(_));
            let h = self.handle(*x)?;
            self.load(dst, &h);
            return Ok(());
        }
        // A function on the prototype.
        let found: Option<BTreeMap<usize, u32>> = t.objs.iter().map(|&o| Some((self.p.class(o)?, self.p.inherited(o, n)?))).collect();
        if let Some(found) = found {
            let mut vals = BTreeMap::new();
            for (c, o) in found {
                self.b.shared |= !matches!(self.p.s.objs[o as usize].kind, Kind::Closure(_));
                vals.insert(c, self.handle(o)?);
            }
            let v = self.pick(obj, &vals)?;
            self.load(dst, &v);
            return Ok(());
        }
        if t.objs.iter().any(|&o| o & LOCAL != 0 || !matches!(self.p.s.objs[o as usize].kind, Kind::Inst(_) | Kind::Literal | Kind::Proto(_))) {
            return Err(format!("property {} of {}", self.p.s.name(n), self.p.s.show(self.group().facts.before[self.idx][obj as usize])));
        }
        self.b.shared = true;
        let (ic, n) = (self.cache(), self.name_index(n));
        let v = self.temp("uint32_t");
        self.line(format!("{{static WhIc c{ic}={{UINT32_MAX,0u}};{v}=wh_own(cage,s{obj},{n}u,&c{ic});}}"));
        self.check(&format!("{v}==SV_EMPTY"));
        self.load(dst, &v);
        Ok(())
    }

    /// Write barrier of a store of register v to the heap object `o`.
    fn barrier(&mut self, o: &str, owner: &Type, v: u8, e: &str) {
        let t = self.reg(v);
        let pointer = !t.objs.is_empty() || t.bits & (STR | UNK | BIG) != 0 || (self.forms[v as usize] != Bool && (t.bits & (DBL | ODD) != 0 || t.lo < SMI_LO || t.hi > SMI_HI) && t.bits & NUM != 0);
        let young = !owner.objs.is_empty() && owner.objs.iter().all(|o| o & LOCAL != 0);
        if pointer && !young {
            self.line(format!("if(!region)wh_barrier(cage,{o},{e});"));
        }
    }

    /// `obj.n = val`
    fn put(&mut self, obj: u8, n: u32, val: u8) -> Res<()> {
        let t = self.object(obj)?;
        self.b.shared |= t.objs.iter().any(|o| self.p.class(*o).is_none());
        let v = self.slot(val);
        if let Some(Some(k)) = self.group().facts.adds.get(&self.idx).copied() {
            // A new field of an object under construction.
            let c = self.p.class(t.objs[0]).ok_or("not a class")?;
            if self.p.classes[c].fields.get(k) != Some(&n) {
                return Err("field without a fixed slot".into());
            }
            let sh = Tables::at(&mut self.tables.shapes, c);
            self.handle(self.p.classes[c].proto)?;
            self.line(format!("WH_SET(s{obj},{k}u,{v});{{uint32_t h_=wh_sh[wh_sho[{sh}]+{}u];memcpy(cage+s{obj}+4u,&h_,4);}}", k + 1));
            return Ok(());
        }
        if let Some(k) = self.field_to_store(obj, &t, n)? {
            self.line(format!("{{uint32_t v_={v};"));
            self.observe_store(obj, &k, n);
            self.line(format!("WH_SET(s{obj},{k},v_);"));
            self.barrier(&format!("s{obj}"), &t, val, "v_");
            self.line("}");
            return Ok(());
        }
        if t.objs.iter().any(|&o| !matches!(self.p.s.objs[(o & !LOCAL) as usize].kind, Kind::Inst(_) | Kind::Literal)) {
            return Err(format!("store to {}", self.p.s.name(n)));
        }
        self.b.shared = true;
        let (ic, n) = (self.cache(), self.name_index(n));
        let s = self.stop();
        self.line(format!("{{static WhIc c{ic}={{UINT32_MAX,0u}};if(WH_RARE(!wh_set_own(cage,s{obj},{n}u,{v},&c{ic}))){s}}}"));
        Ok(())
    }

    fn field_to_store(&mut self, r: u8, t: &Type, n: u32) -> Res<Option<String>> {
        let mut vals = BTreeMap::new();
        for &o in &t.objs {
            let (Some(c), Some(k)) = (self.p.class(o), self.p.slot(o, n)) else { return Ok(None) };
            vals.insert(c, format!("{k}u"));
        }
        self.pick(r, &vals).map(Some)
    }

    // ---- calls ---------------------------------------------------------------------------

    /// Call group g. `this` is a C expression for the receiver's slot.
    #[allow(clippy::too_many_arguments)]
    fn invoke(&mut self, f: &super::solve::Func, g: usize, this: &str, clos: Option<u8>, args: &[u8], dst: u8, forwarded_ctor: Option<bool>) -> Res<()> {
        if let Some(why) = &self.known[g].bad {
            return Err(why.clone());
        }
        if self.tables.graph == Some(self.p.groups[g].key.fn_id) && matches!(f.fa.insts[self.idx].op, CallProp0 { .. }) && form(&self.def_type()) == Slot {
            return self.graph_call(this, dst);
        }
        self.b.callees.insert(g);
        *self.b.calls.entry(g).or_default() += 1;
        let x = &self.p.groups[g];
        let (params, fails, ret) = (x.args.clone(), self.known[g].fails, form(&self.ty(x.ret)));
        let closure = if self.dynamic(g) {
            let c = clos.ok_or("closure unknown")?;
            self.slot(c)
        } else {
            let o = *x.clos.first().unwrap();
            self.handle(o)?
        };
        let mut list = String::new();
        for (k, &p) in params.iter().enumerate() {
            let want = form(&self.ty(p));
            let e = match args.get(k) {
                Some(&r) => self.give(r, want),
                None => match want {
                    Slot => "SV_UNDEFINED".into(),
                    Dbl => "__builtin_nan(\"\")".into(),
                    _ => {
                        self.check("1");
                        "0".into()
                    }
                },
            };
            let _ = write!(list, ",{e}");
        }
        let clos_arg = if self.dynamic(g) { format!(",{closure}") } else { String::new() };
        let ty = match ret { Int => "WhI", Dbl => "WhD", _ => "WhS" };
        let this_v = if this.is_empty() { "SV_UNDEFINED" } else { this };
        // A forwarding constructor enters both the wrapper and its initializer.
        let cost = 1 + usize::from(forwarded_ctor == Some(true));
        self.b.forwarded += cost - 1;
        if self.b.batch.is_none() {
            let need = cost + self.known[g].batch.unwrap_or(0);
            self.check(&format!("fuel<={need}u&&!wh_refuel(&fuel,{need}u)"));
        }
        self.line(if cost == 2 { "fuel-=2u;" } else { "fuel--;" });
        let recursive = self.recursive.contains(&g);
        if recursive {
            self.line("wh_depth--;");
        }
        if let Some(read) = self.view.as_ref().and_then(|v| v.read(self.idx, &self.forms)) {
            let inner = self.known[g].batch.unwrap();
            self.line(format!("{{fuel-={inner}u;{ty} r_={{{read},0u,fuel}};"));
        } else {
            let extra = self.copy_arg(g);
            self.line(format!("{{{ty} r_=wh_{g}(cage,fuel,{this_v},region{clos_arg}{list}{extra});fuel=r_.fuel;"));
        }
        if recursive {
            self.line("wh_depth++;");
        }
        if fails {
            self.b.fails = true;
            let mut live = f.fa.live_after[self.idx];
            live.remove(dst);
            let (n, id) = (f.fa.meta.num_regs, f.fa.fn_id);
            let inst = &f.fa.insts[self.idx];
            let regs = self.frame(&self.forms, &live);
            let fail = self.failure(self.g);
            self.line(format!(
                "if(WH_RARE(r_.st)){{wh_callee(PTAG_OBJECT|{closure},wh_val(cage,{this_v}),{}u,{}u);uint64_t *g_=wh_push({id}u,{n}u,{}u,{}u,{dst}u,0u);{regs}{fail}}}",
                args.len(),
                u8::from(forwarded_ctor.is_some()),
                inst.pc,
                inst.len
            ));
        }
        match forwarded_ctor {
            Some(_) => self.set(dst, Slot, this),
            None => {
                let boxed = match ret {
                    Int => "f64_to_u64((double)r_.v)",
                    Dbl => "wh_dbits(r_.v)",
                    Bool => "(r_.v?ETAG_BOOL|1u:ETAG_BOOL)",
                    _ => "wh_val(cage,r_.v)",
                };
                self.after = Some((dst, boxed.into()));
                let e = if ret == Bool { "(int)r_.v" } else { "r_.v" };
                self.set(dst, ret, e);
                self.after = None;
            }
        }
        self.line("}");
        Ok(())
    }

    /// Call of whatever the analysis found: one function, or one per class of the receiver.
    pub(super) fn call(&mut self, f: &super::solve::Func, this: Option<u8>, clos: Option<u8>, args: &[u8], dst: u8) -> Res<()> {
        // Only a check of the receiver or the closure tells a missing callee from the known ones.
        let throws = self.group().facts.targets[self.idx].contains(&Target::Throws);
        let targets: Vec<Target> = self.group().facts.targets[self.idx].iter().filter(|t| **t != Target::Throws).cloned().collect();
        if targets.is_empty() {
            return Err("nothing to call".into());
        }
        let this_e = match this {
            Some(r) => self.slot(r),
            None => String::new(),
        };
        let mut groups = Vec::new();
        if !throws && targets.len() > 1 && targets.contains(&Target::Native("Function.prototype.call".into())) {
            // `f.call(this, ..)` calls f.
            let (Some(callee), Some((&this, rest))) = (this, args.split_first()) else { return Err("call without a receiver".into()) };
            let [Target::Group(g), _] = targets[..] else { return Err(format!("calls {targets:?}")) };
            let t = self.slot(this);
            return self.invoke(f, g, &t, Some(callee), rest, dst, None);
        }
        for t in &targets {
            match t {
                Target::Group(g) => groups.push(*g),
                Target::Native(n) if targets.len() == 1 && !throws => return self.native(n, this, args, dst),
                _ => return Err(format!("calls {targets:?}")),
            }
        }
        if let ([g], false) = (&groups[..], throws) {
            return self.invoke(f, *g, &this_e, clos, args, dst, None);
        }
        // Different functions: the receiver's class decides.
        let by_class: BTreeMap<usize, usize> = groups.iter().filter_map(|&g| Some((self.p.groups[g].key.class?, g))).collect();
        let Some(r) = this else { return self.by_closure(f, &groups, clos, args, dst) };
        if by_class.len() != groups.len() {
            return self.by_closure(f, &groups, clos, args, dst);
        }
        let before = self.forms.clone();
        for (&c, &g) in &by_class {
            let h = self.handle(self.p.classes[c].proto)?;
            self.line(format!("if(WH_PROTO(s{r})=={h}){{"));
            self.forms.clone_from(&before);
            self.invoke(f, g, &this_e, clos, args, dst, None)?;
            self.line("}else ");
        }
        let s = self.stop();
        self.line(s);
        Ok(())
    }

    /// Different functions without a receiver to tell them apart: the closure decides.
    fn by_closure(&mut self, f: &super::solve::Func, groups: &[usize], clos: Option<u8>, args: &[u8], dst: u8) -> Res<()> {
        let c = clos.ok_or("several functions")?;
        if matches!(self.forms[c as usize], Method(..)) {
            return Err("a method without a value".into());
        }
        let before = self.forms.clone();
        for &g in groups {
            if self.p.groups[g].key.class.is_some() {
                return Err("several methods".into());
            }
            let id = self.p.groups[g].key.fn_id;
            self.line(format!("if(rd_u32(cage+s{c}+4u)=={id}u){{"));
            self.forms.clone_from(&before);
            self.invoke(f, g, "", Some(c), args, dst, None)?;
            self.line("}else ");
        }
        let s = self.stop();
        self.line(s);
        Ok(())
    }

    /// A constructor whose only action is `this.method.apply(this, arguments)`.
    /// Bypass the temporary arguments object only when both lookups have a
    /// unique target. A primitive return also makes constructor completion
    /// identical when the inner method exits to the interpreter.
    fn forwarded_init(&self, g: usize) -> Option<usize> {
        let group = &self.p.groups[g];
        let f = &self.p.s.funcs[group.key.fn_id as usize].fa;
        if f.insts.len() != 8 || f.meta.num_params != 0 || !group.key.fresh {
            return None;
        }
        let op = |i: usize| f.insts[i].op;
        let NewRestArray { dst: rest, start: 0 } = op(0) else { return None };
        let LoadThis(this) = op(1) else { return None };
        let Mov { src, dst } = op(2) else { return None };
        let CallBuiltin { dst: argv, bid: 502, base, argc: 1 } = op(3) else { return None };
        let GetById { dst: method, obj, .. } = op(4) else { return None };
        let GetById { dst: apply, obj: receiver, .. } = op(5) else { return None };
        let CallThis2 { callee, this_r, a0, a1, .. } = op(6) else { return None };
        if !matches!(op(7), RetUndef) || rest != src || dst != base || this != obj || method != receiver
            || (callee, this_r, a0, a1) != (apply, method, this, argv)
            || [dst, argv, method, apply].contains(&this) || rest == this
            || [method, apply].contains(&argv) || method == apply {
            return None;
        }
        let mut targets = group.facts.targets[6].iter();
        let (Some(Target::Group(id)), Some(Target::Native(name)), None) = (targets.next(), targets.next(), targets.next()) else { return None };
        let init = &self.p.groups[*id];
        let ret = self.p.s.types.get(init.ret);
        if name != "Function.prototype.apply" || self.dynamic(*id) || ret.is_obj()
            || init.key.class != group.key.class || self.recursive.contains(&g)
            || [4, 5].iter().any(|&i| self.p.s.types.get(group.facts.def[i]).bits != 0) {
            return None;
        }
        Some(*id)
    }

    fn construct(&mut self, f: &super::solve::Func, callee: u8, args: &[u8], dst: u8) -> Res<()> {
        let targets: Vec<Target> = self.group().facts.targets[self.idx].iter().cloned().collect();
        let makes: Vec<Option<usize>> = self.group().facts.makes[self.idx].iter().copied().collect();
        match (&targets[..], &makes[..]) {
            ([Target::Native(n)], []) => {
                let n = format!("new {n}");
                self.native(&n, None, args, dst)
            }
            ([Target::Group(g)], [Some(c)]) => {
                let (g, c) = (*g, *c);
                let h = self.handle(self.p.classes[c].proto)?;
                let sh = Tables::at(&mut self.tables.shapes, c);
                let cap = (self.p.classes[c].fields.len().max(2) + 1) & !1;
                self.b.allocates = true;
                let o = self.temp("uint32_t");
                self.line(format!("{o}=wh_alloc(cage,{cap}u,wh_sh[wh_sho[{sh}]],{h});"));
                self.check(&format!("!{o}"));
                let init = self.forwarded_init(g).unwrap_or(g);
                self.invoke(f, init, &o, Some(callee), args, dst, Some(init != g))
            }
            _ => Err(format!("new of {targets:?} {makes:?}")),
        }
    }

    // ---- conditions ----------------------------------------------------------------------

    /// C condition: register r is truthy.
    fn truthy(&mut self, r: u8) -> String {
        let t = self.reg(r);
        match self.forms[r as usize] {
            Int => format!("i{r}!=0"),
            Dbl => format!("(d{r}!=0.0&&d{r}==d{r})"),
            Bool => format!("b{r}"),
            Slot if t.bits & !(NULLISH | FALSE) == 0 => format!("(s{r}&7u)==0u"),
            Slot if t.bits & !(NULLISH | BOOL) == 0 => format!("((s{r}&7u)==0u||s{r}==SV_TRUE)"),
            Slot => format!("wh_truthy(cage,s{r})"),
            _ => "1".into(),
        }
    }

    /// C condition: a == b.
    fn equal(&mut self, a: u8, b: u8, strict: bool) -> Res<String> {
        let (x, y) = (self.reg(a), self.reg(b));
        let (fa, fb) = (self.forms[a as usize], self.forms[b as usize]);
        for (r, o, v) in [(b, &y, a), (a, &x, b)] {
            let _ = r;
            let form = self.forms[v as usize];
            if o.objs.is_empty() && (o.bits == NULL || o.bits == UNDEF) && o.rare == 0 {
                if form != Slot {
                    return Ok("0".into());
                }
                let only = if o.bits == NULL { "SV_NULL" } else { "SV_UNDEFINED" };
                return Ok(if strict { format!("s{v}=={only}") } else { format!("(s{v}==SV_NULL||s{v}==SV_UNDEFINED)") });
            }
        }
        match (fa, fb) {
            (Int, Int) => return Ok(format!("i{a}==i{b}")),
            (Bool, Bool) => return Ok(format!("b{a}==b{b}")),
            (Int | Dbl, Int | Dbl) => {
                let (p, q) = (self.dbl(a), self.dbl(b));
                return Ok(format!("{p}=={q}"));
            }
            _ => {}
        }
        if !strict {
            if fa == Slot && fb == Slot && (x.bits | y.bits) & !NULLISH == 0 {
                // In this union the only tagged slots are null and undefined.
                return Ok(format!("(s{a}==s{b}||((s{a}&7u)&&(s{b}&7u)))"));
            }
            // Conversions happen between different kinds, except null and undefined.
            let kind = |t: &Type| (u16::from(t.bits & NUM != 0), u16::from(t.bits & BOOL != 0), u16::from(t.bits & STR != 0), u16::from(t.is_obj()), u16::from(t.bits & (SYM | BIG) != 0));
            let (p, q) = (kind(&x), kind(&y));
            let same = p == q && p.0 + p.1 + p.2 + p.3 + p.4 == 1;
            if same && x.bits & NULLISH != 0 && y.bits & NULLISH != 0 {
                let (p, q) = (self.slot(a), self.slot(b));
                return Ok(format!("wh_alike(cage,{p},{q})"));
            }
            if !same {
                return Err(format!("== of {} and {}", self.p.s.show(self.group().facts.before[self.idx][a as usize]), self.p.s.show(self.group().facts.before[self.idx][b as usize])));
            }
        }
        if (x.bits | y.bits) & BIG != 0 {
            return Err("bigint".into());
        }
        let (p, q) = (self.slot(a), self.slot(b));
        let plain = |t: &Type| t.bits & (STR | DBL | ODD | UNK) == 0 && t.lo >= SMI_LO && t.hi <= SMI_HI;
        Ok(if plain(&x) || plain(&y) { format!("{p}=={q}") } else { format!("wh_same(cage,{p},{q})") })
    }

    fn less(&mut self, a: u8, b: u8, op: &str) -> Res<String> {
        let (fa, fb) = (self.forms[a as usize], self.forms[b as usize]);
        if matches!((fa, fb), (Int | Bool, Int | Bool)) {
            let (p, q) = (self.int(a), self.int(b));
            return Ok(format!("{p}{op}{q}"));
        }
        for r in [a, b] {
            let t = self.reg(r);
            if t.is_obj() || t.bits & !(NUM | UNDEF) != 0 {
                return Err("comparison of non-numbers".into());
            }
        }
        let (p, q) = (self.dbl(a), self.dbl(b));
        Ok(format!("{p}{op}{q}"))
    }

    // ---- instructions --------------------------------------------------------------------

    fn arith(&mut self, dst: u8, a: u8, b: Operand, op: char) -> Res<()> {
        let d = self.def_type();
        let t = self.reg(a);
        let bt = match b { Operand::Reg(r) => self.reg(r), Operand::Int(i) => Type { bits: INT, rare: 0, lo: i, hi: i, objs: Vec::new(), strs: Strs::Of(Vec::new()) } };
        if let (Operand::Reg(y), '+', STR) = (b, op, d.bits) {
            if [&t, &bt].iter().any(|x| x.is_obj() || x.bits & (SYM | BIG) != 0) {
                return Err("+ of an object".into());
            }
            let (p, q) = (self.slot(a), self.slot(y));
            let v = self.temp("uint32_t");
            if t.bits == STR && self.forms[y as usize] == Int && bt.lo >= SMI_LO && bt.hi <= SMI_HI {
                let expr = self.suffix(a, y, &p);
                self.line(format!("{v}={expr};"));
            } else {
                self.line(format!("{v}=wh_concat(cage,{p},{q});"));
            }
            self.check(&format!("!{v}"));
            self.load(dst, &v);
            return Ok(());
        }
        for x in [&t, &bt] {
            if x.is_obj() || x.bits & !(NUM | UNDEF | BOOL | NULL) != 0 {
                return Err(format!("{op} of {}", self.p.s.show(self.group().facts.before[self.idx][a as usize])));
            }
        }
        let fb = match b { Operand::Reg(r) => self.forms[r as usize], Operand::Int(_) => Int };
        let ints = matches!(self.forms[a as usize], Int | Bool) && matches!(fb, Int | Bool);
        if form(&d) == Int && ints {
            let p = self.int(a);
            let q = match b { Operand::Reg(r) => self.int(r), Operand::Int(i) => format!("INT64_C({i})") };
            let v = self.temp("int64_t");
            let small = |t: &Type| t.lo >= i64::from(i32::MIN) && t.hi <= i64::from(i32::MAX);
            match op {
                '%' => {
                    self.check(&format!("{q}==0"));
                    if small(&t) && small(&bt) && t.lo >= 0 && bt.lo >= 0 {
                        self.line(format!("{v}=(int64_t)((uint32_t){p}%(uint32_t){q});"));
                    } else {
                        self.line(format!("{v}={p}%{q};"));
                        if t.lo < 0 { self.check(&format!("{v}==0&&{p}<0")); }
                    }
                }
                '/' => {
                    self.check(&format!("{q}==0||{p}==0||{p}%{q}!=0"));
                    self.line(format!("{v}={p}/{q};"));
                }
                _ => {
                    self.line(format!("{v}={p}{op}{q};"));
                    if op == '*' && d.bits & ODD != 0 {
                        self.check(&format!("{v}==0&&({p}<0||{q}<0)"));
                    }
                    if d.bits & DBL != 0 {
                        self.check(&format!("(uint64_t)({v}+INT64_C({SAFE}))>UINT64_C({})", 2 * SAFE));
                    }
                }
            }
            self.set(dst, Int, &v);
            return Ok(());
        }
        let p = self.number(a)?;
        let q = match b { Operand::Reg(r) => self.number(r)?, Operand::Int(i) => format!("{i}.0") };
        let e = if op == '%' { format!("fmod({p},{q})") } else { format!("{p}{op}{q}") };
        self.set(dst, Dbl, &e);
        Ok(())
    }

    /// Register r converted to a number, as a double.
    fn number(&mut self, r: u8) -> Res<String> {
        let t = self.reg(r);
        if self.forms[r as usize] == Slot && t.bits & (NULL | BOOL | UNDEF) != 0 {
            let v = self.temp("double");
            self.line(format!("if(s{r}==SV_NULL||s{r}==SV_FALSE){v}=0.0;else if(s{r}==SV_TRUE){v}=1.0;else (void)wh_dbl(cage,s{r},&{v});"));
            return Ok(v);
        }
        Ok(self.dbl(r))
    }

    fn bits(&mut self, dst: u8, a: u8, b: Operand, op: &str) -> Res<()> {
        let p = self.wrap(a)?;
        let q = match b { Operand::Reg(r) => self.wrap(r)?, Operand::Int(i) => format!("INT32_C({i})") };
        let e = match op {
            "<<" => format!("(int64_t)(int32_t)((uint32_t)({p})<<(({q})&31))"),
            ">>" => format!("(int64_t)(({p})>>(({q})&31))"),
            ">>>" => format!("(int64_t)((uint32_t)({p})>>(({q})&31))"),
            _ => format!("(int64_t)(({p}){op}({q}))"),
        };
        self.set(dst, Int, &e);
        Ok(())
    }

    fn inst(&mut self, f: &super::solve::Func, op: DecodedOp, cell_action: Action) -> Res<()> {
        self.copy_step(op);
        self.forward();
        let sid = |s: &Self, a: u16| s.p.s.sid(a.into());
        match op {
            LoadGlobal(_) | GetUpval { .. } | GetUpvals { .. } | PutGlobalById { .. } => self.b.shared = true,
            GetGlobalById { .. } => {
                let t = self.def_type();
                self.b.shared |= t.bits & UNK != 0 || t.objs.iter().any(|o|
                    !matches!(self.p.s.objs[(o & !LOCAL) as usize].kind, Kind::Closure(_) | Kind::Native(_)));
            }
            _ => {}
        }
        match op {
            Ret(_) | RetUndef => {
                let want = form(&self.ty(self.group().ret));
                let v = match op {
                    Ret(r) => self.give(r, want),
                    _ => match want {
                        Slot => "SV_UNDEFINED".into(),
                        Dbl => return Err("undefined as a number".into()),
                        _ => return Err("undefined result".into()),
                    },
                };
                let ty = match want { Int => "WhI", Dbl => "WhD", _ => "WhS" };
                let v = if want == Bool { format!("(uint32_t)({v})") } else { v };
                self.line(format!("return ({ty}){{{v},0u,fuel}};"));
            }
            Mov { dst, src } => {
                let from = self.forms[src as usize];
                self.set(dst, from, &Self::name_of(from, src));
            }
            LoadUndef(d) | LoadNull(d) | LoadTrue(d) | LoadFalse(d) | LoadZero(d) => self.constant(d)?,
            LoadI8 { dst, .. } | LoadI32 { dst, .. } => self.constant(dst)?,
            LoadConstF64 { dst, idx } => {
                let v = self.p.s.view.const_f64(idx).ok_or("no constant")?;
                if form(&self.def_type()) == Int {
                    self.constant(dst)?;
                } else {
                    self.set(dst, Dbl, &format!("u64_to_f64(UINT64_C(0x{:x}))", v.to_bits()));
                }
            }
            LoadStr { dst, sid } => {
                let n = self.p.s.sid(sid);
                self.b.strings.insert(n);
                let k = self.name_index(n);
                self.load(dst, &format!("(uint32_t)wh_h[WH_STR+{k}u]|STAG_STRING"));
            }
            LoadThis(d) => self.load(d, "self"),
            LoadGlobal(d) => self.load(d, "wh_vm->global_obj"),
            Add { dst, a, b } | AddN { dst, a, b } => self.arith(dst, a, Operand::Reg(b), '+')?,
            Sub { dst, a, b } | SubN { dst, a, b } => self.arith(dst, a, Operand::Reg(b), '-')?,
            Mul { dst, a, b } | MulN { dst, a, b } => self.arith(dst, a, Operand::Reg(b), '*')?,
            Div { dst, a, b } | DivN { dst, a, b } => self.arith(dst, a, Operand::Reg(b), '/')?,
            Mod { dst, a, b } => self.arith(dst, a, Operand::Reg(b), '%')?,
            AddI8N { dst, src, imm } => self.arith(dst, src, Operand::Int(imm.into()), '+')?,
            IncDec { dst, old, delta } => self.arith(dst, old, Operand::Int(delta.into()), '+')?,
            Neg { dst, src } => match (self.forms[src as usize], form(&self.def_type())) {
                (Int, Int) => {
                    if self.def_type().bits & ODD != 0 {
                        self.check(&format!("i{src}==0"));
                    }
                    self.set(dst, Int, &format!("-i{src}"));
                }
                _ => {
                    let v = self.number(src)?;
                    self.set(dst, Dbl, &format!("-({v})"));
                }
            },
            BitAnd { dst, a, b } => self.bits(dst, a, Operand::Reg(b), "&")?,
            BitOr { dst, a, b } => self.bits(dst, a, Operand::Reg(b), "|")?,
            BitXor { dst, a, b } => self.bits(dst, a, Operand::Reg(b), "^")?,
            Shl { dst, a, b } => self.bits(dst, a, Operand::Reg(b), "<<")?,
            Shr { dst, a, b } => self.bits(dst, a, Operand::Reg(b), ">>")?,
            UShr { dst, a, b } => self.bits(dst, a, Operand::Reg(b), ">>>")?,
            BitAndI8N { dst, src, imm } => self.bits(dst, src, Operand::Int(imm.into()), "&")?,
            BitAndU16N { dst, src, imm } => self.bits(dst, src, Operand::Int(imm.into()), "&")?,
            ShlI8 { dst, src, imm } => self.bits(dst, src, Operand::Int((imm & 31).into()), "<<")?,
            ShrI8 { dst, src, imm } => self.bits(dst, src, Operand::Int((imm & 31).into()), ">>")?,
            UShrI8 { dst, src, imm } => self.bits(dst, src, Operand::Int((imm & 31).into()), ">>>")?,
            BitNot { dst, src } => {
                let v = self.wrap(src)?;
                self.set(dst, Int, &format!("(int64_t)~({v})"));
            }
            Not { dst, src } => {
                let c = self.truthy(src);
                self.set(dst, Bool, &format!("!({c})"));
            }
            Eq { dst, a, b } | StrictEq { dst, a, b } => {
                let c = self.equal(a, b, matches!(op, StrictEq { .. }))?;
                self.set(dst, Bool, &c);
            }
            Neq { dst, a, b } | StrictNeq { dst, a, b } => {
                let c = self.equal(a, b, matches!(op, StrictNeq { .. }))?;
                self.set(dst, Bool, &format!("!({c})"));
            }
            Lt { dst, a, b } => { let c = self.less(a, b, "<")?; self.set(dst, Bool, &c) }
            Le { dst, a, b } => { let c = self.less(a, b, "<=")?; self.set(dst, Bool, &c) }
            Gt { dst, a, b } => { let c = self.less(a, b, ">")?; self.set(dst, Bool, &c) }
            Ge { dst, a, b } => { let c = self.less(a, b, ">=")?; self.set(dst, Bool, &c) }
            Jmp { target } | Jmp32 { target } => { let j = self.jump(f, target); self.line(j) }
            JTrue { cond, target } => { let c = self.truthy(cond); self.branch(f, &c, target) }
            JFalse { cond, target } => { let c = self.truthy(cond); self.branch(f, &format!("!({c})"), target) }
            JLess { a, b: y, target } | JLessN { a, b: y, target } => { let c = self.less(a, y, "<")?; self.branch(f, &c, target) }
            JLeN { a, b: y, target } => { let c = self.less(a, y, "<=")?; self.branch(f, &c, target) }
            IncAndJLessN { ra, rb, target } => {
                // The step completes before the jump, so only it may stop.
                self.arith(ra, ra, Operand::Int(1), '+')?;
                if !matches!((self.forms[ra as usize], self.forms[rb as usize]), (Int | Dbl, Int | Dbl)) {
                    return Err("loop bound".into());
                }
                let (p, q) = match (self.forms[ra as usize], self.forms[rb as usize]) {
                    (Int, Int) => (format!("i{ra}"), format!("i{rb}")),
                    _ => (self.dbl(ra), self.dbl(rb)),
                };
                let to = f.cfg.at[&f.fa.pc_to_idx[&target]];
                let want: Vec<Form> = self.group().facts.entry[to].clone().iter().map(|&t| form(&self.ty(t))).collect();
                let live = f.fa.live_in[f.cfg.blocks[to].start];
                if live.iter().any(|r| want[r as usize] != self.forms[r as usize]) {
                    return Err("loop changes a form".into());
                }
                let fuel = self.fuel(target, &want);
                self.line(format!("if({p}<{q}){{{fuel}goto P{to};}}"));
            }
            JStrictEq { a, b: y, target } => { let c = self.equal(a, y, true)?; self.branch(f, &c, target) }
            JStrictNeq { a, b: y, target } => { let c = self.equal(a, y, true)?; self.branch(f, &format!("!({c})"), target) }
            JStrictEqI8 { a, imm, target } | JStrictNeqI8 { a, imm, target } => {
                let c = match self.forms[a as usize] {
                    Int => format!("i{a}=={imm}"),
                    Dbl => format!("d{a}=={imm}.0"),
                    Bool => "0".into(),
                    _ => format!("s{a}==wh_tag({imm})"),
                };
                let c = if matches!(op, JStrictEqI8 { .. }) { c } else { format!("!({c})") };
                self.branch(f, &c, target)
            }
            JNullish { cond, target } | JNotNullish { cond, target } => {
                let c = if self.forms[cond as usize] == Slot { format!("s{cond}==SV_NULL||s{cond}==SV_UNDEFINED") } else { "0".into() };
                let c = if matches!(op, JNullish { .. }) { c } else { format!("!({c})") };
                self.branch(f, &c, target)
            }
            JTypeOf { src, tag, target } => {
                use ibex_bc::spec::*;
                let (tag, not) = (tag & !TYPEOF_TAG_NEGATE, if tag & TYPEOF_TAG_NEGATE == 0 { "" } else { "!" });
                let c = match self.forms[src as usize] {
                    Int | Dbl => u8::from(tag == TYPEOF_TAG_NUMBER).to_string(),
                    Bool => u8::from(tag == TYPEOF_TAG_BOOLEAN).to_string(),
                    Slot if tag == TYPEOF_TAG_UNDEFINED => format!("s{src}==SV_UNDEFINED"),
                    Slot if self.reg(src).bits & UNK == 0 => format!("wh_typeof(cage,s{src})=={tag}u"),
                    _ => return Err("typeof".into()),
                };
                self.branch(f, &format!("{not}({c})"), target)
            }
            GetById { dst, obj, atom, .. } => { let n = sid(self, atom); self.method_or_get(f, dst, obj, n)? }
            GetLength { dst, obj } => { let n = self.p.s.intern(b"length"); self.get(dst, obj, n)? }
            PutById { obj, val, atom, .. } => { let n = sid(self, atom); self.put(obj, n, val)? }
            GetGlobalById { dst, atom, .. } => {
                let n = sid(self, atom);
                let d = self.def_type();
                if !self.p.s.objs[0].props.get(&n).is_some_and(super::heap::Prop::assigned) && d.objs.is_empty() {
                    return Err(format!("global {}", self.p.s.name(n)));
                }
                if Self::literal(form(&d), &d).is_some() {
                    self.set(dst, form(&d), "0");
                } else if let ([o], 0) = (&d.objs[..], d.bits) {
                    let (o, native) = (*o, matches!(self.p.s.objs[(*o & !LOCAL) as usize].kind, Kind::Native(_)));
                    if native {
                        self.name_index(n);
                        self.forms[dst as usize] = Builtin(n);
                    } else if self.p.paths.get(&o).is_some_and(|(up, step)| *up == 0 && *step == Step::Prop(n)) {
                        let h = self.handle(o)?;
                        self.load(dst, &h);
                    } else {
                        let g = self.global(n);
                        self.load(dst, &format!("rd_u32(cage+{g})"));
                    }
                } else {
                    let g = self.global(n);
                    self.load(dst, &format!("rd_u32(cage+{g})"));
                }
            }
            PutGlobalById { val, atom, .. } => {
                let n = sid(self, atom);
                let v = self.slot(val);
                let g = self.global(n);
                self.line(format!("{{uint32_t v_={v};memcpy(cage+{g},&v_,4);"));
                let none = Type { bits: 0, rare: 0, lo: 0, hi: 0, objs: Vec::new(), strs: Strs::Any };
                self.barrier(&format!("({g}-wh_gobj<4096u?wh_gobj:wh_gov)"), &none, val, "v_");
                self.line("}");
            }
            GetByVal { dst, obj, key } => self.element(dst, obj, Operand::Reg(key))?,
            GetByIdx { dst, obj, idx } => self.element(dst, obj, Operand::Int(idx.into()))?,
            PutByVal { obj, key, val } => self.put_element(obj, Operand::Reg(key), val)?,
            PutByIdx { obj, val, idx } => self.put_element(obj, Operand::Int(idx.into()), val)?,
            GetUpval { dst, idx } => self.upval(dst, idx)?,
            LoadCell { .. } | StoreCell { .. } => self.cell_op(op, cell_action),
            Call { dst, base, argc } => { let a: Vec<u8> = (0..argc).map(|k| base + 2 + k).collect(); self.call(f, Some(base + 1), Some(base), &a, dst)? }
            Call0 { dst, callee } => self.call(f, None, Some(callee), &[], dst)?,
            Call1 { dst, callee, a0 } => self.call(f, None, Some(callee), &[a0], dst)?,
            Call2 { dst, callee, a0, a1 } => self.call(f, None, Some(callee), &[a0, a1], dst)?,
            Call3 { dst, callee, a0, a1, a2 } => self.call(f, None, Some(callee), &[a0, a1, a2], dst)?,
            CallThis0 { dst, callee, this_r } => self.call(f, Some(this_r), Some(callee), &[], dst)?,
            CallThis1 { dst, callee, this_r, a0 } => self.call(f, Some(this_r), Some(callee), &[a0], dst)?,
            CallThis2 { dst, callee, this_r, a0, a1 } => self.call(f, Some(this_r), Some(callee), &[a0, a1], dst)?,
            CallProp0 { dst, obj, .. } => self.call_zero(f, obj, dst)?,
            CallProp1 { dst, obj, a0, .. } => { self.receiver(obj)?; self.call(f, Some(obj), None, &[a0], dst)? }
            CallProp2 { dst, obj, a0, a1, .. } => { self.receiver(obj)?; self.call(f, Some(obj), None, &[a0, a1], dst)? }
            Construct { dst, base, argc } => { let a: Vec<u8> = (0..argc).map(|k| base + 2 + k).collect(); self.construct(f, base, &a, dst)? }
            _ => return Err(format!("{op:?}").split([' ', '(']).next().unwrap_or("?").to_owned()),
        }
        Ok(())
    }

    pub(super) fn receiver(&mut self, r: u8) -> Res<()> {
        let t = self.reg(r);
        if t.objs.is_empty() { Ok(()) } else { self.object(r).map(|_| ()) }
    }

    fn constant(&mut self, r: u8) -> Res<()> {
        let t = self.def_type();
        let (f, l) = (form(&t), Self::literal(form(&t), &t).ok_or("constant")?);
        self.set(r, f, &l);
        Ok(())
    }

    /// A method read only to be called at once needs no value: the call knows its target.
    fn method_or_get(&mut self, f: &super::solve::Func, dst: u8, obj: u8, n: u32) -> Res<()> {
        let d = self.def_type();
        let code = d.bits & !UNDEF == 0 && !d.objs.is_empty() && d.objs.iter().all(|&o| matches!(self.p.s.objs[(o & !LOCAL) as usize].kind, Kind::Closure(_) | Kind::Native(_)));
        if code
            && let Some(at) = crate::typed_emit::callee_site(&f.fa, self.idx, dst, obj)
            && dst != obj
            && !self.group().facts.targets[at].iter().any(|t| matches!(t, Target::Group(g) if self.dynamic(*g)))
        {
            if !self.reg(obj).objs.is_empty() {
                self.object(obj)?;
            }
            self.name_index(n);
            self.forms[dst as usize] = Method(obj, n);
            return Ok(());
        }
        self.get(dst, obj, n)
    }

    fn upval(&mut self, dst: u8, idx: u8) -> Res<()> {
        let c = if self.dynamic(self.g) { "clos".to_owned() } else { let o = *self.group().clos.first().unwrap(); self.handle(o)? };
        self.load(dst, &format!("rd_u32(cage+{c}+OFF_CL_UPVALS+4u*{idx}u)"));
        Ok(())
    }

    fn index(&mut self, k: Operand) -> Res<String> {
        Ok(match k {
            Operand::Int(i) => format!("INT64_C({i})"),
            Operand::Reg(r) => match self.forms[r as usize] {
                Int => format!("i{r}"),
                Dbl => {
                    let t = self.reg(r);
                    self.convert(Dbl, r, &t, Int)
                }
                Slot if self.reg(r).bits & INT != 0 => {
                    let v = self.temp("int64_t");
                    self.check(&format!("!wh_is_smi(s{r})"));
                    self.line(format!("{v}=wh_smi(s{r});"));
                    v
                }
                _ => return Err("index".into()),
            },
        })
    }

    fn element(&mut self, dst: u8, obj: u8, k: Operand) -> Res<()> {
        let t = self.object(obj)?;
        if !self.is_array(&t) {
            return Err("element of a non-array".into());
        }
        let i = self.index(k)?;
        let v = self.temp("uint32_t");
        self.line(format!("{v}=wh_at(cage,s{obj},{i});"));
        self.line(format!("if(WH_RARE({v}==SV_EMPTY)){v}=SV_UNDEFINED;"));
        self.load(dst, &v);
        Ok(())
    }

    fn put_element(&mut self, obj: u8, k: Operand, val: u8) -> Res<()> {
        let t = self.object(obj)?;
        if !self.is_array(&t) {
            return Err("element store to a non-array".into());
        }
        let i = self.index(k)?;
        let v = self.slot(val);
        self.check(&format!("!wh_put(cage,s{obj},{i},{v})"));
        Ok(())
    }

    /// Builtin functions compiled code runs itself.
    fn native(&mut self, n: &str, this: Option<u8>, args: &[u8], dst: u8) -> Res<()> {
        match (n, args) {
            ("Array.prototype.push", [v]) => {
                let t = self.object(this.ok_or("push")?)?;
                if !self.is_array(&t) { return Err("push".into()) }
                let v = self.slot(*v);
                let r = self.temp("int64_t");
                self.line(format!("{r}=wh_append_(cage,s{},{v});", this.unwrap()));
                self.check(&format!("!{r}"));
                self.set(dst, Int, &r);
            }
            ("Array.prototype.pop", []) => {
                let t = self.object(this.ok_or("pop")?)?;
                if !self.is_array(&t) { return Err("pop".into()) }
                let r = self.temp("uint32_t");
                self.line(format!("{r}=wh_pop(cage,s{});", this.unwrap()));
                self.check(&format!("{r}==SV_EMPTY"));
                self.after = Some((dst, format!("wh_val(cage,{r})")));
                self.load(dst, &r);
                self.after = None;
            }
            ("new Array" | "Array", [] | [_]) => {
                let len = match args { [] => "-1".to_owned(), [k] if self.forms[*k as usize] == Int => format!("i{k}"), _ => return Err("array length".into()) };
                if args.len() == 1 { self.check(&format!("{len}<0")) }
                let r = self.temp("uint32_t");
                let objects = args.is_empty() && self.p.packed_objects(&self.def_type());
                self.line(format!("{r}=wh_array(cage,{len},{});", u8::from(objects)));
                self.check(&format!("!{r}"));
                self.load(dst, &r);
            }
            ("Math.floor", [a]) if self.forms[*a as usize] == Int => self.set(dst, Int, &format!("i{a}")),
            ("Math.floor" | "Math.ceil" | "Math.sqrt" | "Math.abs" | "Math.trunc", [a]) => {
                let v = self.number(*a)?;
                let c = match &n[5..] { "abs" => "fabs", x => x };
                self.set(dst, Dbl, &format!("{c}({v})"));
            }
            ("Math.pow", [a, b]) => { let (x, y) = (self.number(*a)?, self.number(*b)?); self.set(dst, Dbl, &format!("pow({x},{y})")) }
            _ => return Err(format!("builtin {n}")),
        }
        Ok(())
    }
}

#[derive(Clone, Copy)]
pub(crate) enum Operand {
    Reg(u8),
    Int(i64),
}
