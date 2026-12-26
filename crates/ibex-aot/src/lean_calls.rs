//! Calls of functions, builtins and methods in the compact convention.
//!
//! @ref LLP 0024#242-property-access — what a method site remembers
use super::inline::Body;
use super::targets::{Held, Targets};
use super::{Lean, Operand::Reg, Webs, in_slots, rest};
use crate::PreparedModule;
use crate::analyze::{DecodedOp as Op, FuncAnalysis};
use std::fmt::Write as _;

/// Builtin methods with a quick form in `lean_natives.h`: their name, the number of arguments, and the receiver. That
/// is an array, a map or a set, a string, a string or an array, a regular expression, a view, a function, or the object
/// with the function itself.
const FORMS: [(&str, std::ops::RangeInclusive<usize>, Of); 57] = [
    ("push", 1..=1, Of::Array), ("pop", 0..=0, Of::Array), ("at", 1..=1, Of::Array), ("join", 0..=1, Of::Array),
    ("get", 1..=1, Of::Collection), ("has", 1..=1, Of::Collection), ("set", 2..=2, Of::Collection), ("add", 1..=1, Of::Collection), ("delete", 1..=1, Of::Collection),
    ("charCodeAt", 1..=1, Of::Text), ("charAt", 1..=1, Of::Text), ("slice", 0..=2, Of::List), ("substring", 1..=2, Of::Text), ("concat", 1..=1, Of::List),
    ("startsWith", 1..=1, Of::Text), ("endsWith", 1..=1, Of::Text), ("localeCompare", 1..=1, Of::Text), ("includes", 1..=1, Of::List), ("indexOf", 1..=1, Of::List),
    ("test", 1..=1, Of::Pattern), ("exec", 1..=1, Of::Pattern), ("match", 1..=1, Of::Text), ("search", 1..=1, Of::Text), ("replace", 2..=2, Of::Text),
    ("isArray", 1..=1, Of::Holder), ("is", 2..=2, Of::Holder), ("keys", 1..=1, Of::Holder), ("hasOwn", 2..=2, Of::Holder), ("fromCharCode", 1..=1, Of::Holder), ("isInteger", 1..=1, Of::Holder), ("isSafeInteger", 1..=1, Of::Holder),
    ("imul", 2..=2, Of::Holder), ("clz32", 1..=1, Of::Holder), ("floor", 1..=1, Of::Holder), ("ceil", 1..=1, Of::Holder), ("round", 1..=1, Of::Holder), ("trunc", 1..=1, Of::Holder), ("max", 2..=2, Of::Holder), ("min", 2..=2, Of::Holder),
    ("getInt8", 1..=2, Of::View), ("getUint8", 1..=2, Of::View), ("getInt16", 1..=2, Of::View), ("getUint16", 1..=2, Of::View), ("getInt32", 1..=2, Of::View), ("getUint32", 1..=2, Of::View), ("getFloat32", 1..=2, Of::View), ("getFloat64", 1..=2, Of::View),
    ("setInt8", 2..=3, Of::View), ("setUint8", 2..=3, Of::View), ("setInt16", 2..=3, Of::View), ("setUint16", 2..=3, Of::View), ("setInt32", 2..=3, Of::View), ("setUint32", 2..=3, Of::View), ("setFloat32", 2..=3, Of::View), ("setFloat64", 2..=3, Of::View),
    ("call", 99..=99, Of::Function), ("apply", 99..=99, Of::Function),
];
#[derive(Clone, Copy)]
enum Of { Array, Collection, Text, List, Pattern, View, Function, Holder }

pub(super) fn named<'a>(prep: &'a PreparedModule<'_>, atom: u16) -> Option<&'a [u8]> { prep.view.string_entry(u32::from(atom)).filter(|s| !s.is_two_byte).map(|s| s.raw) }
fn form(prep: &PreparedModule<'_>, atom: u16, argc: usize) -> Option<(&'static str, Of)> {
    let name = named(prep, atom)?;
    FORMS.iter().find(|(n, count, _)| n.as_bytes() == name && count.contains(&argc)).map(|&(n, _, of)| (n, of))
}
pub(super) fn is_quick(prep: &PreparedModule<'_>, atom: u16, argc: usize) -> bool { form(prep, atom, argc).is_some() || maths(prep, atom).is_some() }
pub(super) fn is_holder(prep: &PreparedModule<'_>, atom: u16, argc: usize) -> bool { matches!(form(prep, atom, argc), Some((_, Of::Holder))) }
fn known(prep: &PreparedModule<'_>, atom: u16) -> Option<(&'static str, Of)> {
    let name = named(prep, atom)?;
    FORMS.iter().find(|(n, _, _)| n.as_bytes() == name).map(|&(n, _, of)| (n, of))
}
pub(super) fn is_builtin(prep: &PreparedModule<'_>, atom: u16) -> bool { known(prep, atom).is_some() }
/// The last entry of `ln_forms` with this name.
fn last(name: &str, of: Of) -> String { format!("{name}{}", match of { Of::Collection => "_weak", Of::List => "_value", _ => "" }) }
/// Which of those entries a method site uses.
pub(super) fn forms(prep: &PreparedModule<'_>, atom: u16) -> String {
    known(prep, atom).map_or_else(String::new, |(name, of)| format!(".form = LQ_{name}, .end = LQ_{} + 1, ", last(name, of)))
}
/// The builtin of numbers that a method of this name usually is.
pub(super) fn maths(prep: &PreparedModule<'_>, atom: u16) -> Option<&'static str> {
    let name = named(prep, atom)?;
    [("max", "MATH_MAX"), ("min", "MATH_MIN"), ("floor", "MATH_FLOOR"), ("ceil", "MATH_CEIL"), ("trunc", "MATH_TRUNC"), ("imul", "MATH_IMUL"), ("pow", "MATH_POW"), ("sqrt", "MATH_SQRT"), ("abs", "MATH_ABS")].iter().find(|(n, _)| n.as_bytes() == name).map(|&(_, bid)| bid)
}
/// The name of the property that a variable in `web` got its value from.
pub(super) fn held(prep: &PreparedModule<'_>, targets: &Targets, body: &Body, webs: &Webs, web: usize) -> Option<u16> { if let Held::Read(atom) = targets.of(prep, body, webs, web, 0) { Some(atom) } else { None } }
/// The name of the property that `web` was read from.
pub(super) fn read_by(fa: &FuncAnalysis, webs: &Webs, web: usize) -> Option<u16> {
    let &[i] = webs.defs[web].as_slice() else { return None };
    if let Op::GetById { atom, .. } = fa.insts.get(i)?.op { Some(atom) } else { None }
}

impl Lean<'_> {
    pub(super) fn call(&mut self, i: usize, dst: u8, callee: u8, this: Option<u8>, regs: &[u8]) {
        let (cv, tv) = (self.u(i, callee), this.map_or("SV_UNDEFINED".to_owned(), |r| self.u(i, r)));
        let args: Vec<String> = regs.iter().map(|&r| self.u(i, r)).collect();
        let arg = |k: usize| args.get(k).map_or("SV_UNDEFINED", String::as_str);
        let generic = if args.len() <= 3 {
            format!("ln_call($T, {cv}, {tv}, {}, {}, {}, {})", arg(0), arg(1), arg(2), args.len())
        } else {
            format!("({}ln_calln($T + {}, {cv}, {tv}, &($T)->v, {}))", in_slots(&args), args.len(), args.len())
        };
        let web = self.webs.input[i][&callee];
        let sure = self.targets.called((self.body.origin(i), self.body.at[i])).or_else(|| self.targets.sure(self.prep, self.body, &self.webs, web)).filter(|id| self.lean.contains(id));
        let hint = sure.or_else(|| self.targets.of(self.prep, self.body, &self.webs, web, 0).likely().filter(|id| self.lean.contains(id)))
            .filter(|&id| rest(self.prep.analyses[id as usize].as_ref().unwrap()).is_none());
        let mut code = "{ uint32_t v; ".to_owned();
        if let Some(id) = hint {
            let meta = &self.prep.analyses[id as usize].as_ref().unwrap().meta;
            if meta.flags & ibex_bc::FUNC_FLAG_CLASS_CTOR == 0 {
                let rest: String = (4..meta.num_params as usize).map(|k| format!("($T)[{}].v = {}; ", k - 4, arg(k))).collect();
                let passed = |k: usize| if k < meta.num_params as usize { arg(k) } else { "0" };
                let direct = format!("{}_lean_{id}($T, {cv}, {tv}, {}, {}, {}, {})", self.prefix, passed(0), passed(1), passed(2), passed(3));
                let need: String = regs.iter().filter(|&&r| self.reads_number(i, r)).map(|&r| self.need(i, r)).collect();
                let body = self.slow(i, &direct).replacen("{ ", &format!("{{ {rest}").replace("$T", &self.across(i).top), 1);
                if sure.is_some() && !self.is_quiet(i) {
                    let _ = writeln!(code, "if (UNLIKELY(!ln_sure(vm, cage, {cv}, {id}u))) {} {need}{body} {} = v; }}", self.fail_throw(i, "ln_not_fn($T)"), self.d(i, dst));
                    self.out += &code;
                    return;
                }
                let test = if sure.is_some() { format!("LIKELY(ln_sure(vm, cage, {cv}, {id}u))") } else { format!("ln_is(vm, cage, {cv}, {id}u)") };
                let _ = write!(code, "if ({test}) {{ {need}{body} }} else ");
            }
        }
        let maths = self.builtin(web);
        if let Some(fast) = self.on_numbers(i, dst, maths, regs, &cv, &generic) { self.out += &format!("{code}{fast} }}\n"); return; }
        let method = if this.is_some() { read_by(self.fa, &self.webs, web) } else { self.held(web).filter(|&atom| matches!(known(self.prep, atom), Some((_, Of::Holder)))) };
        if let Some(quick) = method.and_then(|atom| self.quick_form(i, dst, atom, &tv, &args, Some(&cv))) {
            let _ = write!(code, "if ({quick}) {{}} else ");
        }
        let slow = match (method.and_then(|atom| known(self.prep, atom)), args.len()) {
            (Some(("call", _)), 1..) => {
                let direct = self.slow(i, &format!("f($T, {tv}, {}, {}, {}, {}, {})", arg(0), arg(1), arg(2), arg(3), arg(4)));
                let own = if args.len() == 2 { format!("if (ln_is_native(cage, {tv}, BID_OBJECT_PROTO_HAS_OWN) && {cv} == ln_fn[LQ_call] && (v = {}) != SV_EMPTY) {{}} else ", self.own_check(i, arg(0), regs[1], arg(1))) } else { String::new() };
                format!("{{ LFn f; {own}if (LIKELY({cv} == ln_fn[LQ_call]) && LIKELY((f = ln_through(vm, {tv}, LQ_call)) != NULL)) {direct} else {} }}", self.slow(i, &generic))
            }
            (Some(("apply", _)), 2) => self.slow(i, &format!("ln_apply($T, {cv}, {tv}, {}, {})", arg(0), arg(1))),
            (Some(("push", _)), 2..) => self.slow(i, &format!("({}ln_push_all($T + {}, {cv}, {tv}, &($T)->v, {}))", in_slots(&args), args.len(), args.len())),
            _ => self.slow(i, &generic),
        };
        let _ = writeln!(code, "{slow} {} = v; }}", self.d(i, dst));
        self.out += &code;
    }

    /// The builtin of numbers that the function in `web` most likely is.
    pub(super) fn builtin(&self, web: usize) -> Option<&'static str> { self.method(read_by(self.fa, &self.webs, web).or_else(|| self.held(web))?) }
    pub(super) fn method(&self, atom: u16) -> Option<&'static str> { maths(self.prep, atom) }
    fn held(&self, web: usize) -> Option<u16> { held(self.prep, self.targets, self.body, &self.webs, web) }
    pub(super) fn is_holder_call(&self, web: usize, argc: usize) -> bool { self.held(web).is_some_and(|a| is_holder(self.prep, a, argc)) }

    pub(super) fn construct(&mut self, i: usize, dst: u8, base: u8, argc: u8) {
        let args: Vec<String> = (0..argc).map(|k| self.u(i, base + 2 + k)).collect();
        let cv = self.u(i, base);
        let arg = |k: usize| args.get(k).map_or("SV_UNDEFINED", String::as_str);
        let web = self.webs.input[i][&base];
        let sure = if argc <= 4 {
            self.targets.called((self.body.origin(i), self.body.at[i])).or_else(|| self.targets.sure(self.prep, self.body, &self.webs, web))
                .filter(|&id| self.lean.contains(&id) && {
                    let f = self.prep.analyses[id as usize].as_ref().unwrap();
                    rest(f).is_none() && f.meta.num_params <= 4
                        && (f.meta.flags & (ibex_bc::FUNC_FLAG_ASYNC | ibex_bc::FUNC_FLAG_GENERATOR | ibex_bc::FUNC_FLAG_NON_CONSTRUCTOR | ibex_bc::FUNC_FLAG_DERIVED_CTOR)) == 0
                })
        } else { None };
        if let Some(id) = sure {
            let params = self.prep.analyses[id as usize].as_ref().unwrap().meta.num_params as usize;
            let passed = |k: usize| if k < params { arg(k) } else { "0" };
            let a = self.across(i);
            let direct = format!("{}({})[0].v = p; v = {}_lean_{id}({} + 1, {cv}, p, {}, {}, {}, {}); {}if (UNLIKELY(v == SV_EMPTY)) {} if (TAG(v) != 0) v = ({})[0].v; {}{}",
                a.spill, a.top, self.prefix, a.top, passed(0), passed(1), passed(2), passed(3), a.reload, self.throw(i), a.top, self.recheck(i), self.forget());
            let slow = self.slow(i, &format!("ln_new_ctor($T, {cv}, &C, {}, {}, {}, {}, {argc}u)", arg(0), arg(1), arg(2), arg(3)));
            let _ = writeln!(self.out, "{{ static LCtor C; uint32_t v, p; if (LIKELY(ln_sure(vm, cage, {cv}, {id}u)) && LIKELY((p = ln_alloc_ctor({cv}, &C)) != SV_EMPTY)) {{ {direct} }} else {slow} {} = v; }}", self.d(i, dst));
        } else {
            let call = if argc <= 4 { format!("ln_new_few($T, {cv}, {}, {}, {}, {}, {argc}u)", arg(0), arg(1), arg(2), arg(3)) } else { format!("({}ln_new($T + {argc}, {cv}, &($T)->v, {argc}u))", in_slots(&args)) };
            self.always(i, Some(dst), &call);
        }
    }

    /// A call of `cv` that takes or gives an unboxed number, with `generic` for any other function or argument.
    fn on_numbers(&self, i: usize, dst: u8, known: Option<&'static str>, regs: &[u8], cv: &str, generic: &str) -> Option<String> {
        let (bid, x) = self.numeric(known, regs.len())?;
        if !self.unboxed.contains(&self.webs.output[i][&dst]) && !regs.iter().any(|r| self.unboxed.contains(&self.webs.input[i][r])) { return None; }
        let test: String = regs.iter().zip(["p", "q", "r"]).map(|(&r, out)| format!(" && {}", self.number_of(i, Reg(r), out))).collect();
        let need: String = regs.iter().filter(|&&r| self.reads_number(i, r)).map(|&r| self.need(i, r)).collect();
        Some(format!("{{ double p, q, r; if (LIKELY(ln_is_native(cage, {cv}, BID_{bid})){test}) {{ {} }} else {{ {need}{} }} }} {} = v;", self.number_to(i, dst, x), self.slow(i, generic), self.d(i, dst)))
    }

    pub(super) fn method_site(&mut self, i: usize, atom: u16, ic: u8) -> usize {
        let meth = (self.body.origin(i), atom, ic);
        self.meths.iter().position(|m| *m == meth).unwrap_or_else(|| { self.meths.push(meth); self.meths.len() - 1 })
    }
    pub(super) fn call_prop(&mut self, i: usize, dst: u8, obj: u8, atom: u16, ic: u8, regs: &[u8]) {
        let k = self.method_site(i, atom, ic);
        let o = self.u(i, obj);
        let args: Vec<String> = regs.iter().map(|&r| self.u(i, r)).collect();
        let arg = |k: usize| args.get(k).map_or("SV_UNDEFINED", String::as_str);
        let any = format!("ln_callprop($T, {o}, {}, {}, m, {})", arg(0), arg(1), args.len());
        if let Some(fast) = self.on_numbers(i, dst, self.method(atom), regs, &format!("(ln_knows(cage, {o}, &m->site) ? ln_known_field(cage, {o}, &m->site) : SV_EMPTY)"), &any) {
            let _ = writeln!(self.out, "{{ uint32_t v; LMeth *m = &meths[{k}]; {fast} }}");
            return;
        }
        let mut call = format!("LIKELY(ln_meets(cage, {o}, m)) ? m->code($T, m->cv, {o}, {}, {}, SV_UNDEFINED, m->last) : {any}", arg(0), arg(1));
        let quick = match (named(self.prep, atom), args.len()) {
            (Some(b"call"), 1 | 2) => {
                call = format!("ln_method_call($T, {o}, {}, {}, m, {})", arg(0), arg(1), args.len());
                if args.len() == 2 { format!("ln_tests_own(cage, {o}) && LIKELY((v = {}) != SV_EMPTY)", self.own_check(i, arg(0), regs[1], arg(1))) } else { String::new() }
            }
            (Some(b"apply"), 2) => { call = format!("ln_method_apply($T, {o}, {}, {}, m, 2)", arg(0), arg(1)); String::new() }
            (Some(b"push"), 2) => { call = format!("ln_method_push($T, {o}, {}, {}, m, 2)", arg(0), arg(1)); String::new() }
            _ => self.quick_form(i, dst, atom, &o, &args, None).unwrap_or_default(),
        };
        let slow = self.slow(i, &call);
        let _ = if quick.is_empty() { writeln!(self.out, "{{ uint32_t v; LMeth *m = &meths[{k}]; {slow} {} = v; }}", self.d(i, dst)) }
            else { writeln!(self.out, "{{ uint32_t v; if ({quick}) {{}} else {{ LMeth *m = &meths[{k}]; {slow} }} {} = v; }}", self.d(i, dst)) };
    }

    /// A condition that holds when a builtin method of this name on `o` needs no call, and gives `v` its value. `cv` is
    /// the method when it was read before.
    fn quick_form(&self, i: usize, dst: u8, atom: u16, o: &str, args: &[String], cv: Option<&str>) -> Option<String> {
        let (name, of) = form(self.prep, atom, args.len())?;
        let arg = |k: usize| args.get(k).map_or("SV_UNDEFINED", String::as_str);
        let is = |name: &str| cv.map_or_else(|| "1".to_owned(), |cv| format!("{cv} == ln_fn[LQ_{name}]"));
        let form = match (of, name) {
            (_, "exec" | "replace") if self.is_unread(i, dst) => format!("lq_unread(LQ_{name}, {o}, {}, {}, {})", arg(0), arg(1), args.len()),
            (_, "pop") => format!("lq_pop({o})"),
            (_, "at") => format!("lq_nth({o}, {})", arg(0)),
            (_, "slice" | "substring" | "replace") => format!("lq_{name}({o}, {}, {})", arg(0), arg(1)),
            (Of::Pattern, _) => format!("lq_scan({o}, {}, LQ_{name})", arg(0)),
            (_, "match" | "search") => format!("lq_scan({}, {o}, LQ_{name})", arg(0)),
            (_, "set" | "add") => format!("lq_insert({o}, {}, {}, LQ_{name})", arg(0), arg(1)),
            (Of::View, _) => format!("lq_{name}({o}, {}, {}{})", arg(0), arg(1), if name.starts_with("set") { format!(", {}", arg(2)) } else { String::new() }),
            (_, "isArray") => format!("ln_is_array(vm, {})", arg(0)),
            (_, "keys") => format!("lq_keys({})", arg(0)),
            (_, "fromCharCode") => format!("({0} & 0x80000007u) == STAG_SMI ? ln_unit_text(vm, {0} >> 3) : SV_EMPTY", arg(0)),
            (_, "isInteger") => format!("ln_whole(cage, {}, __DBL_MAX__)", arg(0)),
            (_, "isSafeInteger") => format!("ln_whole(cage, {}, 9007199254740991.0)", arg(0)),
            (Of::Holder, _) => format!("ln_simple(vm, ln_forms[LQ_{name}].bid, {o}, {}, {}, {})", arg(0), arg(1), args.len()),
            _ => format!("lq_{name}({o}, {})", arg(0)),
        };
        let test = match of {
            Of::Array => format!("{} && ln_kind(cage, {o}, CELL_ARRAY)", is(name)),
            Of::Collection => cv.map_or_else(|| format!("ln_form_of(cage, {o}, LQ_{name}) != LN_STD"), |cv| format!("{cv} == ln_fn[ln_form_of(cage, {o}, LQ_{name})]")),
            Of::Text => format!("{} && TAG({o}) == STAG_STRING", is(name)),
            Of::Pattern => format!("{} && TAG({o}) == 0", is(name)),
            Of::List => format!("(TAG({o}) == STAG_STRING ? {} : {} && ln_kind(cage, {o}, CELL_ARRAY))", is(name), is(&last(name, of))),
            Of::View if cv.is_some() => format!("{} && TAG({o}) == 0", is(name)),
            Of::View => format!("TAG({o}) == 0 && LH({o}) >> 32 == ln_std[LQ_{name}]"),
            // Such a function does not look at its receiver, and most were read before this code ran.
            Of::Holder if let Some(cv) = cv => format!("ln_is_native(cage, {cv}, ln_forms[LQ_{name}].bid)"),
            Of::Holder => format!("{o} == ln_std[LQ_{name}]"),
            Of::Function => return None,
        };
        if name == "charCodeAt" { return Some(format!("LIKELY({}) && (LIKELY((v = ln_code_at(cage, {o}, {})) != SV_EMPTY) || (TAG({o}) == STAG_STRING && LIKELY((v = {form}) != SV_EMPTY)))", is(name), arg(0))); }
        if name == "keys" && self.for_in_arrays.contains(&self.webs.output[i][&dst]) {
            let kw = self.webs.output[i][&dst];
            let a = arg(0);
            let f_set = if self.for_in_flat.contains(&kw) { format!(", fh{kw} = ln_flat_hdr(vm, {a})") } else { String::new() };
            let f_clr = if self.for_in_flat.contains(&kw) { format!(", fh{kw} = 0") } else { String::new() };
            return Some(format!("(LIKELY({test}) && LIKELY((v = {form}) != SV_EMPTY) ? (kh{kw} = LH({a}){f_set}, 1) : (kh{kw} = 0{f_clr}, 0))"));
        }
        Some(format!("LIKELY({test}) && LIKELY((v = {form}) != SV_EMPTY)"))
    }

    fn own_check(&self, i: usize, obj: &str, key_reg: u8, key: &str) -> String {
        if let Some(&kw) = self.for_in_key.get(&self.webs.input[i][&key_reg]) {
            format!("(LIKELY(TAG({key}) == STAG_STRING) && LIKELY(TAG({obj}) == 0) && LIKELY(LH({obj}) == kh{kw}) ? SV_TRUE : lq_own({obj}, {key}))")
        } else {
            format!("lq_own({obj}, {key})")
        }
    }

    /// A condition that gives `v` the builtin behind a name with a quick form when `o` has it, and what makes that known.
    pub(super) fn read_method(&self, atom: u16, o: &str) -> Option<(String, String)> {
        let (name, of) = known(self.prep, atom)?;
        let second = last(name, of);
        // A form that knows a prototype, a shape or an object also knows the builtin.
        let read = match of {
            Of::Array => format!("LIKELY(ln_method_of(cage, {o}, CELL_ARRAY, LQ_{name})) && (v = ln_fn[LQ_{name}], 1)"),
            Of::Function => format!("LIKELY(ln_fn_method(cage, {o}, LQ_{name})) && (v = ln_fn[LQ_{name}], 1)"),
            Of::Collection => format!("LIKELY((v = ln_coll_method(cage, {o}, LQ_{name})) != SV_EMPTY)"),
            Of::Text => format!("LIKELY(TAG({o}) == STAG_STRING) && LIKELY((v = ln_fn[LQ_{name}]) != SV_EMPTY)"),
            Of::Pattern => format!("LIKELY(TAG({o}) == 0) && LIKELY(ln_pattern(vm, {o}) != NULL) && LIKELY((v = ln_fn[LQ_{name}]) != SV_EMPTY)"),
            Of::List => format!("TAG({o}) == STAG_STRING ? LIKELY((v = ln_fn[LQ_{name}]) != SV_EMPTY) : LIKELY(ln_method_of(cage, {o}, CELL_ARRAY, LQ_{second})) && (v = ln_fn[LQ_{second}], 1)"),
            Of::View => format!("LIKELY(ln_kind(cage, {o}, CELL_OBJECT)) && LIKELY(LH({o}) >> 32 == ln_std[LQ_{name}]) && LIKELY((v = ln_fn[LQ_{name}]) != SV_EMPTY)"),
            Of::Holder => format!("LIKELY({o} == ln_std[LQ_{name}]) && (v = ln_fn[LQ_{name}], 1)"),
        };
        Some((read, format!("if (LIKELY(TAG(v) == 0) && UNLIKELY((uint8_t)LH(v) == CELL_NATIVE_FN)) ln_admit(LQ_{name}, LQ_{second} + 1, {o}, v, {atom}u);")))
    }
}
