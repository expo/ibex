//! The builtin objects and functions programs use most, as the analysis sees them. Everything
//! else a program reaches is "unknown": its result can be anything and what it is given escapes.

use super::heap::*;
use super::solve::{Args, At, Solver};
use super::state::State;
use super::types::*;

const MATH: &[&str] = &[
    "abs", "acos", "asin", "atan", "atan2", "ceil", "cos", "exp", "floor", "log", "max", "min", "pow", "random", "round", "sin", "sqrt", "tan", "trunc", "sign",
    "log2", "log10", "cbrt", "hypot", "imul", "fround", "clz32",
];
/// Every name a standalone program finds on its global object.
const GLOBALS: &str = "AggregateError Array ArrayBuffer BigInt BigInt64Array BigUint64Array Boolean DataView Date Error EvalError Float32Array Float64Array Function Int16Array Int32Array Int8Array JSON Map Math Number Object Promise Proxy RangeError ReferenceError Reflect RegExp Set String Symbol SyntaxError TypeError URIError Uint16Array Uint32Array Uint8Array Uint8ClampedArray WeakMap WeakRef WeakSet __ibex_now_ms console decodeURI decodeURIComponent encodeURI encodeURIComponent isFinite isNaN parseFloat parseInt print queueMicrotask structuredClone";
const OBJECT_PROTO: &[&str] = &["hasOwnProperty", "isPrototypeOf", "propertyIsEnumerable", "toString", "toLocaleString", "valueOf", "constructor", "__defineGetter__", "__defineSetter__", "__lookupGetter__", "__lookupSetter__", "__proto__"];
const ARRAY_PROTO: &[&str] = &[
    "at", "concat", "copyWithin", "entries", "every", "fill", "filter", "find", "findIndex", "findLast", "findLastIndex", "flat", "flatMap", "forEach", "includes",
    "indexOf", "join", "keys", "lastIndexOf", "map", "pop", "push", "reduce", "reduceRight", "reverse", "shift", "slice", "some", "sort", "splice", "toLocaleString",
    "toReversed", "toSorted", "toSpliced", "toString", "unshift", "values", "with", "constructor", "length",
];
const STRING_PROTO: &[&str] = &[
    "at", "charAt", "charCodeAt", "codePointAt", "concat", "endsWith", "includes", "indexOf", "isWellFormed", "lastIndexOf", "localeCompare", "match", "matchAll",
    "normalize", "padEnd", "padStart", "repeat", "replace", "replaceAll", "search", "slice", "split", "startsWith", "substr", "substring", "toLocaleLowerCase",
    "toLocaleUpperCase", "toLowerCase", "toString", "toUpperCase", "toWellFormed", "trim", "trimEnd", "trimStart", "valueOf", "constructor", "anchor", "big", "bold",
    "link", "sub", "sup", "trimLeft", "trimRight",
];
const FUNCTION_PROTO: &[&str] = &["apply", "bind", "call", "toString", "constructor", "name", "length", "arguments", "caller"];

pub(super) fn proto_of(path: &str) -> Option<&'static str> {
    Some(match path {
        "Object.prototype" => return None,
        "Function.prototype" | "Array.prototype" | "String.prototype" | "Number.prototype" | "Boolean.prototype" | "Symbol.prototype" | "Math" => "Object.prototype",
        _ => "Function.prototype",
    })
}

pub(super) fn global(s: &mut Solver<'_>, n: u32) -> Option<Ty> {
    let name = s.name(n).to_owned();
    match &name[..] {
        "undefined" => Some(s.undef),
        "NaN" => Some(s.types.bits(ODD)),
        "Infinity" => Some(s.types.bits(DBL)),
        "globalThis" => Some(s.types.obj(0)),
        "eval" => {
            s.give_up("eval");
            None
        }
        _ if GLOBALS.split(' ').any(|g| g == name) => {
            let o = s.native(&name);
            Some(s.types.obj(o))
        }
        _ => None,
    }
}

/// Property `n` a builtin object has from the start.
pub(super) fn member(s: &mut Solver<'_>, path: &str, n: u32) -> Option<Ty> {
    let name = s.name(n).to_owned();
    let list = match path {
        "Math" => {
            if MATH.contains(&&name[..]) {
                let o = s.native(&format!("Math.{name}"));
                return Some(s.types.obj(o));
            }
            return ["E", "LN10", "LN2", "LOG10E", "LOG2E", "PI", "SQRT1_2", "SQRT2"].contains(&&name[..]).then(|| s.types.bits(DBL));
        }
        "Object.prototype" => OBJECT_PROTO,
        "Array.prototype" => ARRAY_PROTO,
        "String.prototype" => STRING_PROTO,
        "Function.prototype" => FUNCTION_PROTO,
        "Number.prototype" | "Boolean.prototype" | "Symbol.prototype" => &["toString", "valueOf", "toFixed", "toPrecision", "toExponential", "toLocaleString", "constructor", "description"],
        _ if name == "prototype" && ["Object", "Array", "String", "Function", "Number", "Boolean"].contains(&path) => {
            let o = s.native(&format!("{path}.prototype"));
            return Some(s.types.obj(o));
        }
        "?" => return Some(s.any),
        _ if !path.contains('.') => {
            if !s.known_static(path, &name) {
                return Some(s.any);
            }
            let o = s.native(&format!("{path}.{name}"));
            return Some(s.types.obj(o));
        }
        _ => return None,
    };
    list.contains(&&name[..]).then(|| {
        let o = s.native(&format!("{path}.{name}"));
        s.types.obj(o)
    })
}

impl Solver<'_> {
    fn known_static(&self, path: &str, name: &str) -> bool {
        matches!(
            (path, name),
            ("String", "fromCharCode") | ("Array", "isArray") | ("Object", "keys" | "hasOwn" | "create" | "getPrototypeOf") | ("console", "log" | "error" | "warn" | "info" | "debug")
        ) || (path == "Date" && name == "now")
    }

    fn strings(&mut self) -> Ty {
        self.types.bits(STR)
    }

    /// A new object of `kind`, visible only to the running function.
    pub(crate) fn fresh(&mut self, at: &At, st: &mut State, kind: Kind, proto: &str) -> u32 {
        let o = self.site(kind, at.f, at.pc, at.owner, at.time.clone().filter(|_| at.exact), proto);
        self.renew(at, st, o);
        o
    }

    /// Start tracking a new object of site `o`; an older one it still knew becomes shared.
    pub(crate) fn renew(&mut self, at: &At, st: &mut State, o: u32) {
        self.publish_obj(at, st, o);
        st.locals.insert(o, Local::default());
    }

    pub(crate) fn call_native(&mut self, at: &At, st: &mut State, path: &str, this: Ty, args: &Args, new: bool) -> Option<Ty> {
        let arg = |k: usize| args.list.get(k).copied();
        let first = arg(0).or(args.rest).unwrap_or(self.undef);
        let string = self.strings();
        let int = |s: &mut Self, lo, hi| s.types.int(lo, hi);
        Some(match path {
            "Function.prototype.call" => {
                let rest = Args { list: args.list.iter().skip(1).copied().collect(), rest: args.rest };
                return self.call(at, st, this, first, &rest, false);
            }
            "Function.prototype.apply" => {
                let list = arg(1).unwrap_or(self.undef);
                let objs = self.types.get(list).objs.clone();
                let exact = match objs[..] {
                    [o] if self.types.get(list).bits & !NULLISH == 0 => {
                        let l = if o & LOCAL != 0 { st.locals[&(o & !LOCAL)].tuple.clone() } else { self.objs[o as usize].tuple.clone() };
                        let more = if o & LOCAL != 0 { st.locals[&(o & !LOCAL)].elems.0 } else { self.objs[o as usize].elems };
                        self.objs[(o & !LOCAL) as usize].readers.insert(at.cx);
                        matches!(self.objs[(o & !LOCAL) as usize].kind, Kind::Args).then_some(Args { list: l, rest: (more != NEVER).then_some(more) })
                    }
                    _ => None,
                };
                let spread = exact.unwrap_or_else(|| {
                    let e = self.get_elem(at, st, list);
                    Args { list: Vec::new(), rest: Some(e) }
                });
                return self.call(at, st, this, first, &spread, false);
            }
            "Array" => {
                let o = self.fresh(at, st, Kind::Array, "Array.prototype");
                if args.list.len() > 1 || args.rest.is_some() {
                    let t = args.list.iter().copied().chain(args.rest).fold(NEVER, |t, a| self.types.join(t, a));
                    let t = self.publish(at, st, t);
                    st.locals.get_mut(&o).unwrap().elems = Ty0(t);
                } else if self.types.get(first).bits & !INT & !UNDEF != 0 || !self.types.get(first).objs.is_empty() {
                    st.locals.get_mut(&o).unwrap().elems = Ty0(first);
                }
                self.types.obj(o | LOCAL)
            }
            "Object" if args.list.is_empty() => {
                let o = self.fresh(at, st, Kind::Literal, "Object.prototype");
                self.types.obj(o | LOCAL)
            }
            "Array.prototype.push" | "Array.prototype.unshift" => {
                for a in args.list.iter().copied().chain(args.rest) {
                    self.put_elem(at, st, this, a);
                }
                int(self, 0, u32::MAX.into())
            }
            "Array.prototype.pop" | "Array.prototype.shift" => {
                let e = self.get_elem(at, st, this);
                let gone = self.types.mark_rare(self.undef, UNDEF);
                self.types.join(e, gone)
            }
            "Array.prototype.slice" | "Array.prototype.concat" | "Array.prototype.splice" | "Array.prototype.reverse" => {
                let mut e = self.get_elem(at, st, this);
                for (k, &a) in args.list.iter().enumerate() {
                    let x = match path {
                        "Array.prototype.concat" => {
                            let x = self.get_elem(at, st, a);
                            self.types.join(x, a)
                        }
                        "Array.prototype.splice" if k >= 2 => a,
                        _ => continue,
                    };
                    let x = self.publish(at, st, x);
                    if path.ends_with("splice") {
                        self.put_elem(at, st, this, x);
                    }
                    e = self.types.join(e, x);
                }
                if path.ends_with("reverse") {
                    return Some(this);
                }
                let e = self.publish(at, st, e);
                let o = self.fresh(at, st, Kind::Array, "Array.prototype");
                st.locals.get_mut(&o).unwrap().elems = Ty0(e);
                self.types.obj(o | LOCAL)
            }
            "Array.prototype.join" | "Array.prototype.toString" => {
                let e = self.get_elem(at, st, this);
                self.coerce_primitive(at, st, e);
                string
            }
            "Array.prototype.indexOf" | "Array.prototype.lastIndexOf" | "String.prototype.indexOf" | "String.prototype.lastIndexOf" | "String.prototype.search" => int(self, -1, 1 << 30),
            "Array.isArray" | "Object.hasOwn" | "Object.prototype.hasOwnProperty" | "Object.prototype.isPrototypeOf" | "isNaN" | "isFinite" => self.types.bits(BOOL),
            "Object.keys" => {
                let o = self.fresh(at, st, Kind::Array, "Array.prototype");
                st.locals.get_mut(&o).unwrap().elems = Ty0(string);
                self.types.obj(o | LOCAL)
            }
            "String" | "String.fromCharCode" | "String.prototype.charAt" | "String.prototype.slice" | "String.prototype.substring" | "String.prototype.substr" | "String.prototype.toLowerCase"
            | "String.prototype.toUpperCase" | "String.prototype.trim" | "String.prototype.concat" | "String.prototype.toString" | "Number.prototype.toString" | "Number.prototype.toFixed"
            | "Number.prototype.toPrecision" | "String.prototype.repeat" | "Object.prototype.toString"
                if !new =>
            {
                self.coerce_primitive(at, st, first);
                string
            }
            "String.prototype.charCodeAt" => {
                self.types.put(Type { bits: INT | ODD, rare: ODD, lo: 0, hi: 0xffff, objs: Vec::new(), strs: Strs::Any })
            }
            "String.prototype.split" => {
                let o = self.fresh(at, st, Kind::Array, "Array.prototype");
                st.locals.get_mut(&o).unwrap().elems = Ty0(string);
                self.types.obj(o | LOCAL)
            }
            "parseInt" | "parseFloat" | "Number" if !new => {
                self.coerce_primitive(at, st, first);
                self.types.bits(NUM)
            }
            "Date.now" => int(self, 0, 1 << 52),
            "print" | "console.log" | "console.error" | "console.warn" | "console.info" | "console.debug" => {
                // Printing reads its arguments and may call their `toString`.
                for a in args.list.clone().into_iter().chain(args.rest) {
                    self.coerce_primitive(at, st, a);
                }
                self.undef
            }
            "Object.getPrototypeOf" => {
                let mut r = NEVER;
                for o in self.types.get(first).objs.clone() {
                    self.objs[(o & !LOCAL) as usize].readers.insert(at.cx);
                    r = self.types.join(r, self.objs[(o & !LOCAL) as usize].proto);
                }
                if self.types.get(first).bits != 0 { self.types.join(r, self.any) } else { r }
            }
            _ if path.starts_with("Math.") && !new => {
                let mut t = NEVER;
                for a in args.list.clone().into_iter().chain(args.rest) {
                    let n = self.coerce_number(at, st, a);
                    t = self.types.join(t, n);
                }
                let x = self.types.get(t).clone();
                let only_int = x.bits == INT;
                match &path[5..] {
                    "floor" | "ceil" | "round" | "trunc" if only_int => t,
                    "floor" | "ceil" | "round" | "trunc" => self.types.put(Type { bits: NUM, rare: DBL, lo: -SAFE, hi: SAFE, objs: Vec::new(), strs: Strs::Any }),
                    "max" | "min" if !args.list.is_empty() && args.rest.is_none() => t,
                    "abs" if only_int => int(self, 0, x.hi.max(-x.lo)),
                    "imul" => int(self, i32::MIN.into(), i32::MAX.into()),
                    "clz32" => int(self, 0, 32),
                    "sign" => self.types.put(Type { bits: INT | ODD, rare: ODD, lo: -1, hi: 1, objs: Vec::new(), strs: Strs::Any }),
                    "pow" => self.types.bits(NUM),
                    _ => self.types.bits(NUM),
                }
            }
            _ => {
                for a in args.list.clone().into_iter().chain(args.rest).chain([this]) {
                    self.escape(at, st, a);
                }
                self.any
            }
        })
    }
}


impl super::emit::Emit<'_, '_> {
    // Only the literal in the same basic block is a constant here. A
    // string-typed argument can have different contents at each entry.
    pub(super) fn suffix(&self, a: u8, y: u8, slot: &str) -> String {
        let f = &self.p.s.funcs[self.p.groups[self.g].key.fn_id as usize];
        if self.idx > 0
            && !f.cfg.at.contains_key(&self.idx)
            && let crate::analyze::DecodedOp::LoadStr { dst, sid } = f.fa.insts[self.idx - 1].op
            && dst == a
        {
            let lit = self.p.s.name(self.p.s.sid(sid));
            if lit.len() <= 16 && lit.is_ascii() {
                let bytes: String = lit.bytes().map(|b| format!("\\{b:03o}")).collect();
                return format!(
                    "wh_digits(cage,{slot},i{y},(const uint8_t*)\"{bytes}\",{}u)",
                    lit.len()
                );
            }
        }
        format!("wh_suffix(cage,{slot},i{y})")
    }
}
