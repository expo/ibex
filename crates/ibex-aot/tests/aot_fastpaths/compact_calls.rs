use super::*;

pub(super) fn large(src: &str) -> String {
    // Builtins get their quick forms once a collection has moved them.
    let settle = "{ let moved; for (let i = 0; i < 4e5; i++) moved = { i }; }\n";
    (0..320).map(|i| format!("function pad{i}(a) {{ return a + {i}; }}\n")).collect::<String>() + settle + src
}

/// @ref LLP 0024#24-compact-calling-convention-2026-12-22 — a large program without many loops keeps its
/// results and fuel under the compact convention. This covers what the ordinary code does not share.
#[test]
fn aot_compact_calling_convention_parity_ubsan() {
    let src = large(r##"
const out = [];
function many(a, b, c, d, e, f) { return [a, b, c, d, e, f].join(""); }
function rest(first, ...others) { return first + others.length + others.join(); }
function fib(n) { return n < 2 ? n : fib(n - 1) + fib(n - 2); }
function guarded(x) { let s = ""; try { if (x & 1) throw new Error("odd" + x); s = "even"; } catch (e) { s = e.message; } finally { s += "."; } return s + x; }
class Point { constructor(x, y) { this.x = x; this.y = y; this.z = x + y; this.old = null; } get sum() { return this.x + this.y; } set both(v) { this.x = v; this.y = v; } }
function touch(p, q) { p.old = q; p.x = p.x + 0.5; q.y = p.x; p.z = p.old.y; return p.x + p.z + q.y; }
function retype(o) { const a = o.k; o.grow = a; return o.k + o.grow; }
function store(o, k, v) { o[k] = v; return o[k]; }
const kept = new Point(1, 2);
for (let i = 0; i < 40; i++) {
    const p = new Point(i, i * 1.5);
    out.push(touch(kept, p), touch(p, kept), p.sum, retype(i % 2 ? { k: i } : { a: 1, k: "s" + i }));
    p.both = i; out.push(p.sum, guarded(i), many(i, 1, 2, 3, 4, 5), many(i), rest(i, ...[p.x, i]), rest(i));
}
out.push(fib(12), fib("6"), "6" - 1, [3, 1, 2].map(x => fib(x + 4)), [3, 1, 2].sort((a, b) => a - b));
out.push(fib.call(null, 5), fib.apply(null, [6]), fib.bind(null, 7)(), Math.max(3, 2), Math.round(2.5), Math.floor(-0.5), Math.clz32(1), Math.imul(3, -4));
out.push("ab" < "b", "b" < "ab", "abc" === "ab" + out.length % 1, "abcdefghi"[8], "x".charCodeAt(0), Array.isArray(Array.prototype));
const sparse = Object.create(Array.prototype); const odd = [1]; Object.setPrototypeOf(odd, sparse);
let caught = 0; Object.defineProperty(sparse, 1, { set(v) { caught += v; } });
odd[1] = 5; odd.push(6); out.push(caught, odd.length, Object.is(NaN, NaN), Object.is(0, -0), store({}, "k", 1), store([1], 1, 2.5));
const own = Object.create({ up: 1 }); own.k = 1;
for (let i = 0; i < 3; i++) out.push(Object.prototype.hasOwnProperty.call(own, "k"), own.hasOwnProperty("up"));
try { null.x; } catch (e) { out.push(e.name); }
let text = ""; for (let i = 0; i < 300; i++) text += "piece" + i; out.push(text.length, text.slice(-8));
print(out.join("|"));
"##);
    assert!(ibex_aot::emit_c_module(&compile_js(&src)).unwrap().contains("_lean_"));
    super::in_op::check_parity("compact_calls", &src);
}

/// @ref LLP 0024#242-property-access — a dictionary gives its slots to other fields under one
/// shape id, and the id of a dead one can come back with other slots.
#[test]
fn aot_compact_calls_forget_dictionary_shapes_ubsan() {
    super::in_op::check_parity("compact_dictionaries", &large(r#"
function get(o) { return o.k; }
function make(round, i) {
    const o = {};
    if (round & 1) { o.y = "bad"; o.w = 1; o.q = 3; o.k = "k"; }
    else { if (i & 1) o.z = 1; o.k = "k"; o.y = "bad"; delete o.z; o.w = 1; }
    delete o.w;
    return o;
}
let bad = 0;
for (let round = 0; round < 12; round++) {
    const kept = [];
    for (let i = 0; i < 1200; i++) kept.push(make(round, i));
    for (let k = 0; k < 2; k++) for (const o of kept) if (get(o) !== "k") bad++;
}
print(bad);
function read(o) { return o.gone; } function call(o) { try { return o.gone(); } catch (e) { return e.name; } }
for (const inline of [true, false]) {
    const o = inline ? { a: 1, b: 2, gone() { return "old"; } } : { a: 1, b: 2, c: 3, d: 4, e: 5, gone() { return "old"; } };
    delete o.a; print(typeof read(o), call(o));
    delete o.gone; o.next = () => "new"; print(typeof read(o), call(o));
    delete o.next; Object.defineProperty(o, "own", { get() { return 1; } }); print(typeof read(o), call(o));
}
"#));
}

/// @ref LLP 0024#242-property-access — a long prototype chain costs fuel at each site, and `x++` keeps -0.
#[test]
fn aot_compact_calls_charge_long_prototype_chains_ubsan() {
    super::in_op::check_parity_stepped("compact_chains", &large(r#"
function deep(o, n) { for (let i = 0; i < n; i++) o = Object.create(o); return o; }
function a(o) { return o.x; } function b(o) { return o.x; }
function c(o) { return o.m(); } function d(o) { return o.m(); }
function e(o) { return o.none; } function f(o) { return o.none; }
function inc(x) { return x++; }
function fresh(o) { return o.x; }
// Fill both sites on shallow shapes. Only the first and the cold third site
// pay for the walk below, even when b has always seen a shared hit.
for (let i = 0; i < 6; i++) {
    let o = {x:i}; o["key" + i] = i;
    a(o); b(o);
}
const long = deep({x:42}, 135);
print(a(long), b(long), fresh(long));
let sum = 0;
const objects = [1, 3, 63, 64, 65, 66, 130, 200].map(n => deep({ x: n, m() { return 2; } }, n));
for (let i = 0; i < 5; i++) for (const o of objects) sum += a(o) + b(o) + c(o) + d(o) + (e(o) === f(o) ? 1 : 0);
print(sum, Object.is(inc(-0), -0), Object.is(inc("-0"), -0));
"#), "1", false);
}

/// @ref LLP 0024#242-property-access — built-in iterators have one shape and different prototypes.
#[test]
fn aot_compact_calls_tell_iterators_apart_ubsan() {
    super::in_op::check_parity("compact_iterators", &large(r#"
function a(it) { return it.next; } function b(it) { return it.next; } function c(it) { return it.next; } function d(it) { return it.next; }
function step(it) { return it.next().value; } function steps(it) { return it.next().value; }
const own = it => Object.getPrototypeOf(it).next;
for (const extra of [false, true]) {
    const all = [[1].values(), new Map([["k", 2]]).values(), new Set([3]).values(), "4"[Symbol.iterator]()];
    if (extra) for (const it of all) it.extra = 1;
    const [x, y, z, t] = all;
    print(a(x) === own(x), b(y) === own(y), c(z) === own(z), d(t) === own(t), step(x), steps(y));
}
const seen = [];
function walk(list, change) { let n = 0; for (const x of list) { seen.push(String(x)); if (++n > 9) break; if (change) change(x, n); } }
const map = () => new Map([["a", 1.5], ["b", {}], ["c", undefined], ["d", 4]]), set = new Set([1, "two", 3.25, null]), arrays = [[1, "x", 2.5], [1.5, 2.5], [1, , 3], []];
for (let round = 0; round < 3; round++) {
    let m = map();
    walk(m.keys(), k => m.delete(k)); m = map(); walk(m.values(), (v, n) => m.set("n" + n, n)); m = map(); walk(m.keys(), (k, n) => { if (n === 2) m.clear(); });
    m = map(); walk(m, k => { for (const v of m.values()) if (v === 4) break; });
    m = map(); walk(m, ([k]) => m.delete(k)); m = map(); walk(m, (pair, n) => { pair.push(n); m.set("p" + n, pair[1]); });
    walk(set, x => { set.delete(x); if (round < 2) set.add(x); });
    for (const list of arrays) { walk(list); walk(list, (x, n) => { if (n === 1 && list.length < 9) list.push("p" + round); }); }
}
print(seen.join());
"#));
}

/// @ref LLP 0024#242-property-access — two VMs give one shape id to different layouts.
#[cfg(unix)]
#[test]
fn aot_compact_calls_keep_the_shapes_of_one_vm() {
    let ibc = compile_js(&large(r#"
const first = Object.isFrozen(Object.prototype);
function get(o) { return o.k + o.p; }
let bad = 0;
for (let j = 0; j < 400; j++) {
    // Extra shapes in the second VM, so that some layouts meet whatever the distance of the ids is.
    if (!first && j % 10 === 9) { const d = {}; d["d" + j] = 0; }
    const o = {}; o["u" + j] = 0;
    if (first) { o.p = "p"; o.k = "k"; } else { o.k = "k"; o.p = "p"; }
    for (let i = 0; i < 20; i++) if (get(o) !== "kp") bad++;
}
print(first, bad);
"#));
    let c = ibex_aot::emit_c_module(&ibc).unwrap();
    let (head, main) = c.split_once("int main(void) {\n    return ").unwrap();
    let run = main.split_once(';').unwrap().0;
    let c = format!("{head}int main(int argc, char **argv) {{ (void)argc; int a = {run}; argv[1] = \"--no-lockdown\"; return a | {run}; }}\n");
    let dir = TempDir::new("compact_vms");
    let bin = dir.path().join("vms").with_extension(EXE_EXTENSION);
    ibex_aot::link_c_with_runtime(&c, 0, &bin, &ensure_aot_rt_lib(), &CompileAotOptions::default()).unwrap();
    let out = Command::new(bin).arg("--print-fuel").output().unwrap();
    assert!(out.status.success());
    assert_eq!(String::from_utf8_lossy(&out.stdout), "true 0\nfalse 0\n");
}

/// @ref LLP 0024#245-stack-traces — every function of a trace has its name and position, also below
/// callbacks, getters, constructors and ordinary frames.
#[test]
fn aot_compact_calls_keep_stack_traces_ubsan() {
    super::in_op::check_parity("compact_traces", &large(r#"
function inner(x) { if (x > 1) throw new Error("boom" + x); return x; }
function middle(x) { const a = x + 1;
  return inner(a) + a; }
function leaf(o) { return o.x.y; }
function five(a, b, c, d, e) { return middle(e); }
class A { constructor(v) { this.v = v; if (v < 0) this.bad(); } get g() { return middle(5); } bad() { null.f(); } }
function* gen() { yield middle(1); }
const list = [() => middle(1), () => leaf({}), () => new A(-1), () => new A(1).g, () => middle.call(null, 7), () => middle(...[4]),
  () => five(1, 2, 3, 4, 5), () => [1, 2].map(x => middle(x)), () => [3].forEach(x => { middle(x); }), () => "abc".replace(/b/, () => middle(2)),
  () => middle.bind(null, 9)(), () => missing, () => (1)(), () => ({ valueOf() { return middle(3); } }) + 1, () => [...gen()]];
for (const f of list) { try { f(); print("no error"); } catch (e) { print(e.stack); } }
function trace(skip) { const o = {}; Error.captureStackTrace(o, skip); return o.stack; }
function traced() { return trace(trace) + trace(traced) + trace(middle) + trace(); }
function deep(n) { return n === 0 ? new Error("deep").stack : deep(n - 1) + ""; }
print(traced(), deep(3), deep(100));
// Same bytecode, distinct closures. A skip target can also be absent from the stack.
function make(label) {
    return function relay(next, cut) {
        if (next) return next(null, cut);
        const o = { label };
        Error.captureStackTrace(o, cut);
        return o.stack;
    };
}
const a = make("outer"), b = make("inner");
print(a(b, a), a(b, b), a(b, make("absent")), b(a, b), a(a, a));
"#));
}

/// @ref LLP 0024#241-values-and-roots — a box made for a `Map` value, a getter between a `typeof` and its
/// test, and closures pushed by a loop. Spread calls, bound calls, bound getters
/// and setters of globals cost what they cost the interpreter.
#[test]
fn aot_compact_calls_root_values_and_check_targets_ubsan() {
    super::in_op::check_parity_stepped("compact_roots", &large(r#"
function inner(m, k) { const a = { v: "ALIVE" }; let x = 0; for (let i = 0; i < 600; i++) x = m.get(k); return a.v + ":" + x; }
function bounce(depth, m, k) { return depth > 0 ? bounce(depth - 1, m, k) : inner(m, k); }
function roots() {
    const m = new Map([["k", 1.5]]);
    for (let i = 0; i < 1000; i++) { const own = [i], r = bounce(20, m, "k"); if (r !== "ALIVE:1.5" || own[0] !== i) return r; }
}
const trigger = { get g() { let a = null; for (let i = 0; i < 60001; i++) a = [{ p: i, q: i + 1, r: i + 2, s: i + 3 }, i, { p: i }]; return a; } };
function kind(x, t) { const k = typeof x; const u = t.g; return (k === "function") + ":" + (u !== null); }
let kinds = 0;
for (let i = 0; i < 2; i++) if (kind(() => i, trigger) === "true:true") kinds++;
print(roots(), kinds);
function two() { const a = []; for (let i = 0; i < 4; i++) { a.push(() => "x" + i); a.push(() => "y" + i); } return a[0]() + a[1]() + a[2]() + a[7](); }
print(two());
function first(a, b) { return a + b; }
function spread(own, list) { let s = 0; for (let i = 0; i < 40000; i++) s += first(...list) + ((a) => own + a)(...list); return s; }
const bound = first.bind(null, 1);
print(spread(1, [1.5, 2.5]), bound(2), bound.call(null, 2), bound.apply(null, [2]));
const lazy = Object.defineProperty({}, "a", { get: function (k) { return this[k]; }.bind({ get a() { return 1; } }, "a") });
function read() { return lazy.a; } function readAgain() { return lazy.a; }
print(read(), readAgain(), readAgain());
let stored = 0; Object.defineProperty(globalThis, "slot", { set(v) { stored += v; } });
for (let i = 0; i < 3; i++) slot = i + 0.5;
print(stored);
"#), "200000", false);
}

/// @ref LLP 0024#242-property-access — functions share properties only when they have the same implicit ones.
#[test]
fn aot_compact_calls_tell_kinds_of_functions_apart_ubsan() {
    super::in_op::check_parity("compact_functions", &large(r#"
function made(f) { return f.constructor.name; } function proto(f) { return typeof f.prototype; }
function name(f) { return f.name; } function size(f) { return f.length; }
function plain(a, b) {} function other(a) {} async function later() {} function* many() {} class Made { m() {} }
delete other.name; delete other.length;
for (const f of [() => 1, plain, other, later, many, Made, new Made().m, Math.max, plain.bind(null)]) print(made(f), proto(f), name(f), size(f));
function first(x) { return x.prototype; } function second(f) { return f.prototype; } function third(f) { return f.prototype; }
for (const x of [{ a: 1 }, { b: 1 }, { c: 1 }, { d: 1 }, () => 1]) first(x);
print(typeof second(plain), typeof third(function () {}), name(other), name(plain), third.name);
let error = ""; try { plain.prototype.x = 1; } catch (e) { error = e.name; } print(error, new plain().x);
"#));
}

/// @ref LLP 0024#241-values-and-roots — accessors that only read themselves still meet the stack limit, a
/// hole read from the prototype is not the closure stored next to it, and a full heap ends the program.
#[test]
fn aot_compact_calls_stop_at_stack_and_heap_limits() {
    let ibc = compile_js(&large(r#"
const tries = [
    () => ({ get x() { return this.x; } }).x, () => { ({ set y(v) { this.y = v; } }).y = 1; },
    () => ({ get 0() { return this[0]; } })[0], () => +{ valueOf() { return +this; } },
];
for (const f of tries) try { f(); print("none"); } catch (e) { print(e.name); }
function pick(own) { const kept = "own"; const a = []; if (own) a[0] = () => kept; const f = a[0]; try { return f(); } catch (e) { return e.name; } }
Array.prototype[0] = () => "inherited"; print(pick(true), pick(false));
Array.prototype[0] = 42; print(pick(true), pick(false)); delete Array.prototype[0];
function first(s) { const { "0": x } = s; return x; }
String.prototype[0] = "inherited"; print(first(""), first("abc")); delete String.prototype[0];
function fill() {
    const a = []; for (let i = 0; i < 260000; i++) a.push("s");
    let x = 1.25;
    for (let i = 0; i < 260000; i++) { x += 0.125; if (typeof x !== "number") { print("leak", typeof x); return; } a[i] = x; }
    print("fits");
}
fill();
"#));
    let dir = TempDir::new("compact_limits");
    let bin = dir.path().join("limits").with_extension(EXE_EXTENSION);
    let opts = CompileAotOptions { rt_lib_path: Some(ensure_aot_rt_lib()), ..Default::default() };
    compile_aot_binary(&ibc, &bin, &opts).unwrap();
    let out = Command::new(bin).args(["--no-lockdown", "--max-heap-mb", "1"]).output().unwrap();
    assert_eq!(String::from_utf8_lossy(&out.stdout), "RangeError\n".repeat(4) + "own inherited\nown TypeError\ninherited a\n");
    assert!(String::from_utf8_lossy(&out.stderr).contains("out of memory"), "{out:?}");
}

/// @ref LLP 0024#246-arguments-callbacks-and-text — arguments without an array, callbacks without frames,
/// text in place and the own properties of functions give what the interpreter gives.
#[test]
fn aot_compact_calls_avoid_short_lived_values_ubsan() {
    let src = large(r##"
const out = [];
function count() { let s = arguments.length + ":"; for (let i = 0; i < arguments.length + 1; i++) s += arguments[i] + ","; return s; }
function late(a, b, c, d, e) { const o = { a, e }; return arguments.length > 5 ? [arguments[5], arguments[7], arguments[-1], arguments[0.5], o.e] : arguments[2]; }
function pick(k, ...others) { return others[k]; }
function first() { return [{ v: 1 }, arguments[0], arguments[-0], arguments[1]]; }
for (let i = 0; i < 4; i++) {
    out.push(count(), count(i), count(1.5, "x", null, {}, i, 6, 7), late(1, 2, 3), late(1, 2, 3, 4, 5, 6, i).join());
    out.push(pick(0, "a", i), pick("1", "a", i), pick("length", "a", i), pick(3, "a"), typeof pick("map", 1), first(i, "t").slice(1).join());
    out.push(count.apply(null, Array.from({ length: 30 }, (_, k) => k * i)), count.call(null, i, 2), [5, 6].map(count).join(";"), new (function () { this.n = arguments.length; })(1, 2).n);
}

let text = "", wide = "\u0142";
for (let i = 0; i < 700; i++) {
    text += "piece".slice(0, i % 6); text += i; text += "a much longer piece of text"; text += i * 1e6; text += -i; text += i / 4;
    wide += "x" + i; wide += i; wide += "\u0142"; wide += "";
}
const half = text; text += "one"; const other = half + "two";
out.push(text.length, text.slice(-40), other.slice(-9), wide.length, wide.slice(-30), wide.charCodeAt(0), "" + 7, "" + 42, "" + 99999999, "" + 100000000, "a" + 0, "" + "b", "c" + "", "" + "");
let sum = 0; for (let i = 0; i < text.length; i++) sum = (sum * 31 + text.charCodeAt(i)) | 0; for (let i = 0; i < wide.length; i++) sum = (sum * 31 + wide.charCodeAt(i)) | 0;
out.push(sum);

function Plain() {} function Named() {} Named.title = "t"; Named.extra = 1; const arrow = () => 1; arrow.title = "arrow";
function title(f) { return f.title; } function missing(f) { return f.missing; } function call(f) { return typeof f.call; }
for (let i = 0; i < 6; i++) { for (const f of [Plain, Named, arrow, Math.max, class { static title = i; }]) out.push(title(f), missing(f), call(f)); if (i === 2) Named.title = "u"; if (i === 4) delete Named.title; }
function Moving() {} Moving.old = "old"; Moving.title = "moving"; Moving.last = 1;
for (let i = 0; i < 6; i++) { out.push(title(Moving), missing(Moving)); if (i === 2) { delete Moving.title; Moving.missing = "found"; } if (i === 4) { delete Moving.old; Moving.title = "back"; } }

const holes = [1, , 3, , 5], big = []; for (let i = 0; i < 300; i++) big.push(i / 2);
const self = { k: 10 };
for (const list of [[1, 2, 3], ["a", "", "c"], [1.5, 2.5], [], holes, big, [{ v: 1 }, null]]) {
    out.push(list.map((v, i, all) => [v, i, all.length].join()).join("|"), list.filter(v => v).length, list.some(v => v === 3), list.every(v => v), String(list.find(v => v > 2)));
    out.push(list.reduce((a, v, i) => a + i + v, "r").length, Object.keys(list.map(v => v)).length); let seen = 0; list.forEach(function (v, i) { seen += i + this.k; }, self); out.push(seen);
}
const moving = [1, 2, 3, 4]; out.push(moving.map((v, i, all) => { if (i === 0) { all.length = 2; } if (i === 1) all.push(9, 9); return v; }).length, moving.join());
const growing = [1, 2]; growing.forEach(v => growing.push(v + 0.5)); out.push(growing.join());
for (const m of ["map", "filter", "forEach", "some", "every", "find", "reduce"]) try { [1, 2, 3][m]((a, v) => { if (a === 2 || v === 2) throw new Error(m); return a; }, 0); } catch (e) { out.push(e.message); }
class List extends Array {} for (const f of [count, List]) for (const l of [[1, 2], List.from([1.5, 2])]) for (const go of [() => f.apply(null, l), () => f(...l), () => Reflect.apply(f, null, l)]) try { out.push(go()); } catch (e) { out.push(e.message); }
out.push([1, 2, 3].map(function (v) { return v + arguments.length; }).join(), [[3, 1], [2]].map(a => a.map(b => a.filter(c => c >= b).length)).join("/"));

const shapes = [{}, { a: 1 }, { b: 1, a: 2, c: 3, d: 4, e: 5 }, Object.create({ up: 1 }, { own: { value: 1, enumerable: true } }), Object.create(null)];
for (let i = 0; i < 3; i++) for (const o of shapes) { let s = ""; for (const k in o) s += k; out.push(s, Object.keys(o).join()); if (i === 1) o.later = i; }
print(out.join("|"));
"##);
    let c = ibex_aot::emit_c_module(&compile_js(&src)).unwrap();
    assert!(c.contains("ln_arg_slow(S"), "arguments still need an array");
    super::in_op::check_parity("compact_values", &src);
}

/// @ref LLP 0024#247-numbers-and-elements — numbers outside their slots, elements of every kind of array
/// and sorting give what the interpreter gives.
#[test]
fn aot_compact_calls_keep_numbers_and_elements_ubsan() {
    let src = large(r##"
const out = [], show = v => Object.is(v, -0) ? "-0" : typeof v + ":" + String(v);
function mixed(a, b) { let x = a * b, y = x - 1; for (let i = 0; i < 3; i++) { y = y / 3 + x; if (i === 1) x = y - 0.5; } return [x, y, x < y, -x, x === y, x | 0, y % 7]; }
function kept(a) { let x = a - 0.5; try { x = x * 2; if (x > 3) throw x; x = x - 1; } catch (e) { return [e, x]; } finally { out.push(show(x)); } return [x]; }
function late(a) { let x = a * 1.5; const get = () => x; x = x + 1; return get() + x; }
function text(a) { let x = a - 0; const s = x + "!" + x; return s + (x + x); }
function maths(a, b) { return [Math.max(a, b), Math.min(a, b), Math.pow(a, b), Math.floor(a), Math.ceil(a), Math.abs(b), Math.sqrt(a), Math.imul(a, b), Math.trunc(b), Math.round(b), Math.min(a, b, 1), Math.max(a, b, 2, 3), Math.pow(a, 2)].map(show).join(); }
for (const a of [0, -0, 1, 2.5, -3.25, NaN, Infinity, 268435455, 2 ** 40, "4", "x", null, undefined]) for (const b of [1, -0, 0.5, 2, NaN, "2"]) out.push(mixed(a, b).map(show).join(), kept(a).map(show).join(), late(a), text(a), maths(a, b));
for (const bad of [() => mixed(1n, 1), () => mixed({ valueOf() { throw new Error("v"); } }, 1), () => maths(1n, 2)]) try { bad(); } catch (e) { out.push(e.name); }
for (const f of [a => a | 0, a => a & 65535, a => a >>> 1, a => a - 1, a => 1 - a, a => a << a]) for (const v of [5n, { valueOf: () => 5n }, "6", null]) try { out.push(f(v)); } catch (e) { out.push(e.message); }
out.push(mixed({ valueOf() { return 3; } }, 2).join());
const max = list => list[0]; function widest(x, n) { let w = x * 0.5; for (let i = 0; i < n; i++) w = w * 1.25; return max([w]) + Math.max(w, n * 0.75); } out.push(widest(3, 5), widest(-1, 2));

const views = [Uint8Array, Int8Array, Uint8ClampedArray, Int16Array, Uint16Array, Int32Array, Uint32Array, Float32Array, Float64Array].map(T => new T(8));
const buffer = new ArrayBuffer(24); views.push(new Float64Array(buffer, 8), new Uint32Array(buffer, 4, 3), new BigInt64Array(2), [0, 0.5, 1.5], [1, , 3], ["a", "b"], new Array(5), new Array(70), []);
function put(a, i, v) { a[i] = v; } function add(a, i) { a[i] = a[i] + 1; } function get(a, i) { return a[i]; } function sum(a) { let s = 0; for (let i = 0; i < a.length; i++) s += a[i] * 2; return s; }
for (const a of views) {
    for (const [i, v] of [[0, 300.7], [1, -1], [2, 4294967295], [3, "7"], [9, 1], [-1, 5], [1.5, 2]]) try { put(a, i, v); } catch (e) { out.push(e.name); }
    try { add(a, 0); out.push(show(sum(a))); } catch (e) { out.push(e.name); }
    for (const i of [0, 1, 2, 3, 7, 8, 100, -1, -40000, 1.5, "0", "x"]) out.push(show(get(a, i)));
    out.push(a.length);
}
const holes = []; holes[3] = 1; holes[-1] = "minus"; out.push(show(get(holes, 0)), get(holes, -1), show(get(holes, -2)));
const frozen = Object.freeze([1, 2]); try { put(frozen, 0, 5); } catch (e) { out.push(e.name); } out.push(frozen.join());
function push(a, v) { return a.push(v); } function pop(a) { return a.pop(); }
for (const values of [[1, 2, "x", 3], ["x", 1.5], [1.5, {}], [undefined, null], [-0, NaN]]) { const a = []; for (const v of values) out.push(push(a, v)); for (let i = 0; i < 6; i++) out.push(show(pop(a))); }
for (const a of [frozen, holes, new Array(3)]) try { push(a, 1); out.push(show(pop(a)), show(pop(a)), a.length); } catch (e) { out.push(e.name); }

const orders = [(a, b) => a - b, (a, b) => b - a, (a, b) => 0, (a, b) => a < b ? -1 : 1, (a, b) => String(a % 7 - b % 7), () => NaN, () => undefined, (a, b) => ({ valueOf() { return b - a; } })];
for (const n of [0, 1, 2, 7, 8, 9, 40, 64, 65, 200]) orders.forEach(order => { let calls = 0, trace = 0; const a = Array.from({ length: n }, (_, i) => (i * 37) % 101); a.sort((x, y) => { calls++; trace = (trace * 31 + x * 7 + y) | 0; return order(x, y); }); out.push(a.join(), calls, trace); });
out.push([{ k: 2 }, { k: 1 }, , undefined].sort((a, b) => a.k - b.k).length, ["b", undefined, "a"].sort((a, b) => a < b ? -1 : 1).join());
const moving = Array.from({ length: 30 }, (_, i) => 30 - i); moving.sort((a, b) => { if (a === 5) moving.length = 3; return a - b; }); out.push(moving.length, moving.slice(0, 5).join());
try { [3, 2, 1, 4, 5, 6, 7, 8, 9].sort((a, b) => { if (a === 1 || b === 1) throw new Error("stop"); return a - b; }); } catch (e) { out.push(e.message); }

const long = "a literal that is longer than the forty units compared at once", wide = "\u0142\u00f3d\u017a";
function same(s) { return [s === "", s === "a", s === "abc", "abd" !== s, s === "a literal that is longer than the forty units compared at once", s === "\u0142\u00f3d\u017a", s === "caf\u00e9"].map(Number).join(""); }
for (const s of ["", "a", "ab" + "c", "ab" + "d", long, long.slice(0, 30) + long.slice(30), wide, "caf" + "\u00e9", 1, null, {}]) out.push(same(s));
function code(s, i) { return s.charCodeAt(i); } for (const s of ["abc", wide, "x".repeat(300) + "y", { charCodeAt: i => i + 1 }]) for (const i of [0, 2, 300, -1, 1.5, "1", undefined]) out.push(show(code(s, i)));
print(out.join("|"));
"##);
    let c = ibex_aot::emit_c_module(&compile_js(&src)).unwrap();
    assert!(c.contains("ln_number_at(vm, r0") && c.contains("ln_literal(vm, "), "numbers and literals still need their slots");
    super::in_op::check_parity("compact_numbers", &src);
}

/// @ref LLP 0024#247-numbers-and-elements — a loop keeps its numbers through the least of three, booleans, bytes and
/// an iterator around it, and finds the elements of an array that is longer than its storage.
#[test]
fn aot_compact_calls_run_loops_on_numbers_ubsan() {
    let src = large(r##"
const out = [], show = v => Object.is(v, -0) ? "-0" : typeof v + ":" + String(v);
function most(a, b, c, n) { let x = a, y = c, s = 0; for (let i = 0; i < n; i++) { x = Math.min(x, b, y); y = Math.max(y * 0.5, x, c); s = s + x * 2 - y; } return [x, y, s, Math.min(a, b, c), Math.max(a, b, c), Math.min(a, b), Math.max(b, c)].map(show).join(); }
function count(list, x) { let n = 0, m = 0; for (let i = 0; i < list.length; i++) { n += list[i] === x; m = m + (list[i] < x) + n; } return n + ":" + m; }
function flags(a, b) { return [a + b, a - b, a * b, a / b].map(show).join(); }
function bytes(to, from, by) { let s = 0; for (let i = 0; i < to.length; i++) { to[i] = from[i] * by; s = s + to[i] / 2; } return show(s) + to.join(); }
function rows(entries, row) { let s = 0; for (const [k, v] of entries) for (let i = 1; i < row.length; i++) { row[i] = Math.min(row[i - 1] + 1, row[i] + v, i + (k === i)); s += row[i]; } return s + row.join(); }
const values = [0, -0, 1, -2.5, NaN, Infinity, 268435455, 2 ** 40, "3", undefined, null, true];
for (const a of values) for (const b of values) { out.push(flags(a, b)); for (const c of [0, -0, 7, 0.5, NaN]) out.push(most(a, b, c, 5)); }
for (const x of [1, 1.5, "1", NaN]) for (const list of [[1, 2, 1, 1], [1.5, 1, 1.5, 0], ["1", 1, , "1"], new Uint8Array([1, 0, 1])]) out.push(count(list, x));
for (const T of [Uint8Array, Uint8ClampedArray, Int8Array, Int16Array, Float32Array, Array]) for (const by of [1, 0.5, -1.7, 300.3, 1e12, NaN]) out.push(bytes(new T(6).fill(9), [0, 1, 255, 256.5, -1, 3.5], by), bytes(new T(3).fill(9), new Uint8Array([1, 128, 255]), by));
for (const n of [1, 2, 9]) { const map = new Map(Array.from({ length: n }, (_, i) => [i, i * 0.5])); for (const entries of [map, [...map], map.entries()]) out.push(rows(entries, [0, 5, 2.5, 7]), rows(entries, new Uint8Array([0, 5, 2, 7]))); }
for (const a of [new Array(70), [], new Array(3)]) { for (const [i, v] of [[0, 1], [1, "x"], [2, 5.5], [3, 7]]) a[i] = v; for (const i of [0, 1, 2, 3, 60]) out.push(a[i]); out.push(a.length); }
print(out.join("|"));
"##);
    let c = ibex_aot::emit_c_module(&compile_js(&src)).unwrap();
    assert!(["x = f64_to_u64(p", "(uint8_t)js_to_i32(", " == SV_TRUE)", "ibex_js_max(ibex_js_max("].iter().all(|part| c.contains(part)), "a loop has no copy");
    super::in_op::check_parity("compact_loops", &src);
}

/// @ref LLP 0024#242-property-access — accessors, properties outside the object, the size of a collection and
/// the methods of builtins at sites with many shapes.
#[test]
fn aot_compact_calls_share_every_kind_of_property_ubsan() {
    super::in_op::check_parity("compact_properties", &large(r##"
const out = [];
class Base { constructor(n) { for (let i = 0; i < n; i++) this["f" + i] = i; this.own = n; this.last = 0; } get twice() { return this.own * 2; } get length() { return this.own + 1; } set both(v) { this.own = v; this.last = v; } get size() { return "s" + this.own; } get byteLength() { return -1; } }
class Wide extends Base { m0() {} m1() {} m2() {} m3() {} m4() {} m5() {} m6() {} m7() {} m8() {} m9() {} get deep() { return this.last; } get none() { return undefined; } pop() { return "own pop"; } get(k) { return k + this.own; } has(k) { return !k; } push(k) { this.last = k; return "own push"; } call(a, b) { return [a, b].join(); } apply(a, b) { return "apply" + a + b; } }
function read(o) { return [o.twice, o.length, o.size, o.byteLength, o.deep, o.none, o.missing, o.own, o.last, typeof o.getInt8].map(String).join(); }
function write(o, v) { o.last = v; o.own = v + 1; o.both = v + 2; o.fresh = v; o.late = v; return o.last + o.own; }
const map = new Map([["a", 1], [NaN, 2], [0, 3]]), set = new Set(["a", 1]), text = "text", list = [1, 2];
const all = [map, set, text, list, new WeakMap(), new DataView(new ArrayBuffer(8), 2), new Uint16Array(3), new ArrayBuffer(5), /x/g, () => 1, Math.max, 5, true];
for (let i = 0; i < 24; i++) all.push(new (i & 1 ? Base : Wide)(i));
for (let round = 0; round < 3; round++) for (const o of [{}, [1], ...all]) out.push(read(o));
for (let round = 0; round < 3; round++) for (const o of all.slice(13)) out.push(write(o, round), Object.keys(o).length, read(o));
map.set("b", 1); set.delete("a"); out.push(read(map), read(set));
let error = ""; for (const o of [null, undefined, { get length() { throw new Error("length"); } }]) try { out.push(o.length); } catch (e) { out.push(e.message); }

function pop(o) { return o.pop(); } function push(o, v) { return o.push(v); } function get(o, k) { return o.get(k); } function has(o, k) { return o.has(k); }
function call(f, a) { return f.call(a); } function call2(f, a, b) { return f.call(a, b); } function apply(f, a, b) { return f.apply(a, b); }
function who(x) { "use strict"; return String(this) + x + arguments.length; } const wide = all[37 - 24], bound = who.bind("bound"), titled = function (x) { return "titled" + x; }; titled.extra = 1;
for (let i = 0; i < 4; i++) {
    out.push(pop(list), pop(wide), push(list, i), push(wide, i), get(map, "a"), get(map, NaN), get(map, -0), get(map, "no"), get(wide, i), has(map, 0), has(set, 1), has(set, "a"), has(wide, i));
    for (const f of [who, bound, titled, wide, String.prototype.toUpperCase]) for (const args of [[], [1, 2], { length: 2, 0: "z" }]) out.push(call(f, "this"), call2(f, "this", i), apply(f, "this", args));
    for (const bad of [() => pop(null), () => push({}, 1), () => get(set, 1), () => call({}, 1), () => apply(who, 1, 2)]) try { bad(); } catch (e) { out.push(e.name); }
}

function scan(re, s) { const found = []; re.lastIndex = 1; let m; while ((m = re.exec(s)) !== null) found.push(m[0], re.lastIndex); re.lastIndex = "2"; found.push(typeof re.lastIndex, re.test(s)); return found.join(); }
out.push(scan(/a/g, "aabaca"), scan(/b/g, "abab"), scan(/a/g, "")); try { "use strict"; const re = Object.freeze(/a/g); re.lastIndex = 3; out.push(re.lastIndex); } catch (e) { out.push(e.name); }
const view = new DataView(new ArrayBuffer(16), 1);
for (const kind of ["Int8", "Uint8", "Int16", "Uint16", "Int32", "Uint32", "Float32", "Float64"]) for (const little of [true, false, undefined]) { view["set" + kind](3, -5.5, little); out.push(view["get" + kind](3, little), view.getUint8(4)); }
for (const bad of [() => view.getUint8(15), () => view.setInt32(13, 1), () => view.getFloat64(-1)]) try { bad(); } catch (e) { out.push(e.name); }
out.push(view.getUint8(), view.setUint8(0, 300), view.getUint8("0"), view.byteLength);
const helpers = {}; for (const name of ["extra", "more"]) helpers[name] = 1; function copy(from) { const { extra, ...rest } = from; return Object.keys(rest).join(); } out.push(copy(helpers), copy(all[20]));
print(out.join("|"));
"##));
}

/// @ref LLP 0024#242-property-access — index keys of plain objects: own, added, inherited, absent and refused ones. And
/// computed names.
#[test]
fn aot_compact_calls_find_index_keys_ubsan() {
    super::in_op::check_parity("compact_index_keys", &large(r#"
function get(o, i) { return o[i]; }
function set(o, i, v) { o[i] = v; return o[i]; }
function refused(o, i, v) { try { o[i] = v; return "set"; } catch (e) { return e.name; } }
const out = [], proto = { 5: "up" };
let seen = 0;
Object.defineProperty(proto, 6, { get() { return "got" + seen; }, set(v) { seen += v; } });
const frozen = Object.freeze({ 1: "a" }), fixed = Object.defineProperty({ 2: "b" }, 1, { value: "c" });
for (let i = 0; i < 30; i++) {
    const own = { a: 1 }, child = Object.create(proto), gone = { 1: "x", 2: "y", z: 3 }, bare = Object.create(null);
    for (let k = 0; k < 9; k++) out.push(get(own, k), set(own, k, k * i), get(own, k), get(child, k), get(bare, k));
    for (let k = 4; k < 9; k++) out.push(set(child, k, i), get(child, k));
    delete gone[1]; out.push(get(gone, 1), get(gone, 2), set(gone, 2, i), set(gone, 1, "back"), get(gone, 1), Object.keys(gone).join());
    out.push(refused(frozen, 1, i), refused(frozen, 2, i), refused(fixed, 1, i), refused(fixed, 2, i), get(fixed, 1), get(fixed, 2));
    out.push(get(own, "3"), own[-1], own[1.5], set(own, 99999999, i), get({ b: i }, 7));
    if (i === 20) proto[3] = "late";
    if (i === 25) delete proto[5];
}
const named = {}; for (let i = 0; i < 9; i++) for (const n of [8, 9, 12, 16, 17]) { const k = "name of something".slice(-n) + (i & 1); out.push(set(named, k, i), get(named, k), get(named, k)); }
print(out.join("|"));
"#));
}

/// @ref LLP 0024#242-property-access — collections with the prototype of a class, which can change.
#[test]
fn aot_compact_calls_know_collection_classes_ubsan() {
    super::in_op::check_parity("compact_collection_classes", &large(r#"
class Count extends Map { add(k) { const n = (this.get(k) ?? 0) + 1; this.set(k, n); return n; } get total() { let n = 0; for (const v of this.values()) n += v; return n; } }
class Named extends Count { get size() { return "named" + super.size; } has(k) { return "has" + super.has(k); } }
class Bag extends Set { get(k) { return "bag" + k; } get total() { return this.size * 2; } }
class Other extends Map { add(k) { return "other" + k; } }
const reads = [(m, k) => m.add(k), m => m.size, (m, k) => m.get(k), (m, k) => m.has(k), m => m.total, m => m.extra, m => m.length, (m, k) => m.delete(k), m => m.constructor.name];
const out = [], all = [new Count(), new Named(), new Bag(), new Other(), new Map(), new Set(), Object.assign(new Count(), { extra: 1 })];
function every(k) { for (const m of all) for (const read of reads) try { out.push(read(m, k)); } catch (e) { out.push(e.name); } }
for (let i = 0; i < 20; i++) every(i % 3);
Other.prototype.add = k => "late" + k; Object.defineProperty(Bag.prototype, "total", { value: 5 }); delete Named.prototype.has; Count.prototype.extra = "new"; every(1); every(2);
Object.setPrototypeOf(all[3], Named.prototype); Object.setPrototypeOf(all[5], Bag.prototype); all[2].extra = "own"; every(1); every(2);
print(out.map(v => v instanceof Set || v instanceof Map ? "self" : String(v)).join("|"));
"#));
}

/// @ref LLP 0024#249-builtin-methods — the quick forms of `at` and `Object.hasOwn`, and the fuel of long lists.
#[test]
fn aot_compact_calls_find_positions_and_own_keys_ubsan() {
    super::in_op::check_parity("compact_positions", &large(r#"
class List extends Array {} class At { at(k) { return "at" + String(k); } }
const out = [], sub = List.from([7, 8]), shaped = Object.assign([1, 2], { at: k => "own" + String(k) }), proxy = new Proxy({ a: 1 }, { getOwnPropertyDescriptor(o, k) { out.push("trap"); return Reflect.getOwnPropertyDescriptor(o, k); } });
const lists = [[1, 2, 3], [1.5, NaN, -0], [1, , 3], [], [{}, "s", null, 2 ** 31, -5], Object.freeze([1, "2", 3]), new Array(3), sub, shaped, "text", new Uint8Array([5, 6]), new At()];
const holders = [{ a: 1, 0: 2, 1.5: 3 }, ["a"], Object.freeze([1]), "text", function name(a) {}, Object.create({ a: 1 }), Object.create(null, { a: { get() { throw 1; } } }), new Uint8Array(2), new Map(), 5, null, undefined, proxy, sub, Array];
const at = (o, k) => o.at(k), has = (o, k) => Object.hasOwn(o, k), one = o => Object.hasOwn(o), seen = (l, v) => [l.includes(v), l.indexOf(v)], show = v => Object.is(v, -0) ? "-0" : typeof v === "object" && v ? "object" : String(v);
for (let round = 0; round < 3; round++) {
    for (const o of lists) for (const k of [0, 1, 2, 3, -1, -3, -4, 1.7, -0.5, NaN, "1", undefined, null, true, 2 ** 31, -(2 ** 40), { valueOf: () => 1 }, Symbol.iterator, 1n]) try { out.push(show(at(o, k))); } catch (e) { out.push(e.name); }
    for (const o of holders) for (const k of ["a", "length", "name", "prototype", "size", "none", 0, "0", 1, -1, 1.5, NaN, Symbol.iterator, null]) try { out.push(has(o, k), one(o)); } catch (e) { out.push(e.name); }
}
for (let n = 1023; n < 4098; n = n === 1024 ? 4096 : n + 1) { const a = []; for (let i = 0; i < n; i++) a.push("v" + i); out.push(a.includes("v" + (n - 1)), a.indexOf(n), a.slice().length, a.slice(1).length, (function (...r) { return r.length; })(...a)); }
for (let i = 0; i < 3; i++) for (const l of [["a", 0], ["a", -0], [0.5, 0]]) for (const zero of [0, -0]) out.push(seen(l, zero));
print(out.join("|"));
"#));
}

/// @ref LLP 0001#33-object-model-hidden-classes-and-inline-caches — sites that know the shape from before a delete.
#[test]
fn aot_compact_calls_follow_deleted_properties_ubsan() {
    super::in_op::check_parity("compact_deletes", &large(r#"
class Node { constructor(n) { this.kind = "node"; this.list = n; this.at = {}; } walk(f) { const id = "i" + (this.last = (this.last || 0) + 1); this.at[id] = 0; let s = 0; while (this.at[id] < this.list) { s += f(this.at[id]); this.at[id] += 1; } delete this.at[id]; return s; } }
const out = [], up = { get c() { return "up" + this.a; }, d: "inherited" }, mark = Symbol("mark");
const read = o => [o.a, o.b, o.c, o.d, o[mark], o[7], "c" in o, Object.hasOwn(o, "d")].map(String).join(), drop = (o, k) => { try { return delete o[k]; } catch (e) { return e.name; } }, put = (o, k, v) => { try { o[k] = v; } catch (e) { out.push(e.name); } };
const makes = [() => ({ a: 1, b: 2 }), () => Object.create(up, { a: { value: 3, writable: true, enumerable: true, configurable: true } }), () => new Node(3), () => ({ value: 1, done: true }), () => Object.getOwnPropertyDescriptor(up, "d"), () => ["x"], () => function named() {}, () => ({ a: 1, get c() { return this.a; } }), () => Object.create(null)];
for (let round = 0; round < 4; round++) for (const make of makes) {
    const o = make();
    for (const k of ["c", "d", mark, 7]) { put(o, k, round); out.push(read(o)); out.push(drop(o, k), read(o)); }
    for (let i = 0; i < 12; i++) put(o, "p" + i, i);
    out.push(o.p11, o.p3); for (let i = 11; i > 2; i--) drop(o, "p" + i); out.push(o.p11, o.p3, o.p2, Object.keys(o).join());
    put(o, "z", 1); put(o, "p3", "again"); out.push(Object.keys(o).join(), JSON.stringify(o), Object.keys({ ...o }).length);
    for (const k in o) { if (k === "p0") drop(o, "p3"); if (k === "p1") put(o, "p3", "late"); if (k === "z") { drop(o, "p3"); put(o, "y", 1); } out.push(k); }
    drop(o, "p1"); put(o, "p1", "last"); out.push(Object.keys(o).join(), drop(o, "p1"), drop(o, "none"), read(o));
    if (round > 1) { (round > 2 ? Object.freeze : Object.preventExtensions)(o); out.push(drop(o, "p2"), o.p2); put(o, "p2", 5); out.push(o.p2, Object.keys(o).join()); }
}
for (let i = 0; i < 5; i++) { const n = new Node(i); out.push(n.walk(x => x + (x < 2 ? n.walk(y => y) : 0)), Object.keys(n.at).length, Object.keys(n).join()); }
const base = { a: 1 }, child = Object.create(base); for (let i = 0; i < 4; i++) { base.b = i; out.push(child.b); delete base.b; out.push(child.b, "b" in child); }
print(out.map(String).join("|"));
"#));
}

/// @ref LLP 0024#242-property-access — a site that knows a builtin forgets it with a change of the prototype.
#[test]
fn aot_compact_calls_forget_replaced_builtins() {
    let ibc = compile_js(&large(r#"
const f = [a => a.push(1), a => a.pop(), m => m.get("k"), m => m.has("k"), s => s.charCodeAt(0), g => g.call(null, 1), g => g.apply(null, [1]), a => a.at(-1)];
const on = [[], [], new Map([["k", 1]]), new Set(["k"]), "a", x => x, x => x, [2]], names = ["push", "pop", "get", "has", "charCodeAt", "call", "apply", "at"];
for (let round = 0; round < 3; round++) print(f.map((g, i) => String(g(on[i]))).join());
const code = "".charCodeAt, last = s => { let i = 0; return s.charCodeAt(i++); }; let asked = 0; for (let i = 0; i < 2e5; i++) f.last = [i];
Object.defineProperty(String.prototype, "charCodeAt", { configurable: true, get() { asked++; return code; } }); print(last("a"), last("b"), last("c"), asked);
Object.defineProperty(String.prototype, "charCodeAt", { value: code, writable: true });
let at = 0; const view = new DataView(new ArrayBuffer(8)), read = o => { try { return o.getInt32((at++, 0)); } catch (e) { return e.name; } }; Number.prototype.getInt32 = view.getInt32; print(read(view), read(view), read(-1));
names.forEach((name, i) => { Object.getPrototypeOf(on[i])[name] = () => name; });
print(f.map((g, i) => String(g(on[i]))).join());
const holes = [, 1]; function hole(a, i) { return a[i]; } print(hole(holes, 0), hole(holes, 5), hole(holes, -1));
Array.prototype[0] = "zero"; Object.prototype[5] = "five"; Object.prototype[-1] = "minus"; print(hole(holes, 0), hole(holes, 5), hole(holes, -1));
function sum(list) { let s = 0; for (const x of list) s += x; return s; } const first = sum([1, 2]);
Object.getPrototypeOf([].values()).next = function () { this.n = (this.n || 0) + 1; return { done: this.n > 3, value: 10 }; }; print(first, sum([1, 2]));
"#));
    let dir = TempDir::new("compact_replaced");
    let bin = dir.path().join("replaced").with_extension(EXE_EXTENSION);
    compile_aot_binary(&ibc, &bin, &CompileAotOptions { rt_lib_path: Some(ensure_aot_rt_lib()), ubsan: true, ..Default::default() }).unwrap();
    let out = Command::new(bin).arg("--no-lockdown").output().unwrap();
    assert_eq!(String::from_utf8_lossy(&out.stdout), "1,undefined,1,true,97,1,1,2\n2,undefined,1,true,97,1,1,2\n3,undefined,1,true,97,1,1,2\n\
        97 98 99 3\n0 0 TypeError\npush,pop,get,has,charCodeAt,call,apply,at\nundefined undefined undefined\nzero five minus\n3 30\n", "{out:?}");
}

/// @ref LLP 0024#242-property-access — a `get` trap costs what a call costs, and its result is checked.
#[test]
fn aot_compact_calls_run_get_traps_ubsan() {
    super::in_op::check_parity("compact_proxies", &large(r##"
let s = 0; const out = [];
function rd(q) { let n = 0; for (let i = 0; i < 9; i++) { n += q.a; n += q.length; n += q[i & 1]; } return n; }
function m(q, x) { let n = 0; for (let i = 0; i < 9; i++) { n += q.twice(i); n += q.get(x); } return n; }
function t(f) { try { out.push(f()); } catch (e) { out.push(String(e)); } }
const base = { a: 1, 0: 5, 1: 6, length: 7, twice(x) { return x * 2 + this.a; }, get(x) { return x; }, get acc() { return this.a + 1; } };
const pass = { get(q, k, r) { s++; return q[k]; } };
t(() => rd(new Proxy(base, pass))); t(() => m(new Proxy(base, pass), 3)); t(() => rd(new Proxy([4, 5, 6], pass)));
t(() => rd(new Proxy(new Proxy(base, pass), pass))); t(() => rd(new Proxy(function (a, b) {}, pass))); t(() => rd(new Proxy(base, {})));
t(() => rd(new Proxy(base, { get: Reflect.get }))); t(() => rd(new Proxy(base, { get: (q, k) => [q, k, {}].length })));
t(() => rd(new Proxy(base, { get() { throw new Error("no"); } }))); t(() => rd(new Proxy(base, { get: 5 })));
const fixed = Object.freeze({ a: 1 }); t(() => rd(new Proxy(fixed, { get() { return 2; } })));
const rv = Proxy.revocable(base, pass); t(() => rd(rv.proxy)); rv.revoke(); t(() => rd(rv.proxy));
t(() => { const q = new Proxy(base, pass); let n = 0; for (let i = 0; i < 5; i++) n += q.acc; return n; });
t(() => { const q = new Proxy(base, pass); let n = 0; for (let i = 0; i < 5; i++) { const { a, length } = q; n += a + length + (q?.a ?? 1); q.a = i; } return n; });
t(() => { const q = new Proxy(base, { get(o, k) { return "x" + String(k) + "y".repeat(3); } }); let n = ""; for (let i = 0; i < 300; i++) n = q["k" + i] + q[i] + q[Symbol.iterator]; return n; });
print(JSON.stringify(out), s);
"##));
}

/// @ref LLP 0024#248-known-kinds — what the compiler knows about a value never changes a result.
#[test]
fn aot_compact_calls_know_kinds_ubsan() {
    super::in_op::check_parity("compact_kinds", &large(r##"
const out = [], sym = Symbol("s"), nan = 0 / 0, joined = "a" + out.length;
const values = [undefined, null, true, false, 0, -0, nan, 1, -1, 1.5, 2 ** 40, "", "a", joined, "a0", "number", 0n, 1n, 2n ** 70n, 2n ** 70n, sym, {}, [], () => 1, print, Math.max];
function same(a, b) { return a === b; } function not(a, b) { return a !== b; } function truth(a) { return a ? 1 : 0; }
function zero(a) { return a === 0 ? "zero" : a === 1 ? "one" : a === -1 ? "minus" : a === 100 ? "far" : "none"; }
function type(a) { const t = typeof a; return t === "number" ? 1 : t === "string" ? 2 : t === "function" ? 3 : t === "object" ? 4 : t === "nonsense" ? 5 : t !== "undefined" ? 6 : 7; }
function kept(a) { const t = typeof a; return t === "string" ? t : t + "!"; } function only(a) { return typeof a === "symbol" || typeof a === "bigint" || typeof a === "boolean"; } function none(a) { return typeof a === "array" || "Number" == typeof a; }
for (const a of values) { out.push(truth(a), !a, zero(a), type(a), kept(a), only(a), none(a), a === null, a === undefined, a == null); for (const b of values) out.push(+same(a, b), +not(a, b), +Object.is(a, b)); }
function flag(x) { return x > 1; } function count(x) { return x < 1 ? 0 : count(x - 1) + 1; } function text(x) { return x ? "t" + x : ""; } function mixed(x) { if (x === 0) return 0; if (x === 1) return ""; if (x === 2) return null; if (x === 3) return; return x * 0.5; }
function big(x) { return x * x; } function late(x) { let v = null; for (let i = 0; i < x; i++) { if (v) v = v + "x"; else v = i ? i : ""; } return v; }
async function soon(x) { return x > 1; } function* steps(x) { return x; } function falls(x) { if (x) return true; }
for (let i = 0; i < 5; i++) {
    out.push(flag(i) ? 1 : 0, count(i) ? 1 : 0, count(i) === 0, text(i) ? 1 : 0, text(i) === "", text(i) === "t1", mixed(i) ? 1 : 0, mixed(i) === 0, mixed(i) === 1, falls(i) ? 1 : 0, falls(i) === undefined);
    out.push(soon(i) ? 1 : 0, typeof soon(i) === "object", steps(i) ? 1 : 0, typeof steps(i) === "object", late(i), late(i) ? 1 : 0, typeof big(i) === "number", big(BigInt(i)) ? 1 : 0, big(BigInt(i)) === 4n, typeof big({ valueOf() { return 3n; } }));
}
let moved = function (x) { return x; }; function use(x) { return moved(x) ? 1 : 0; } out.push(use(0)); moved = () => "later"; out.push(use(0), typeof moved(0) === "string");
const proto = { up: 1, get got() { return this.k; } }, near = Object.create(proto), many = {}; near.k = 0; for (let i = 0; i < 30; i++) many["f" + i] = i;
function reads(o) { return [o.up, o.got, o.k, o.f20, o.gone].map(String).join(); }
for (let i = 0; i < 4; i++) { out.push(reads(near), reads(many), reads([i]), reads("s"), reads(i)); if (i === 1) proto.gone = "found"; if (i === 2) { delete proto.up; near.gone = "own"; } }
const has = Object.prototype.hasOwnProperty; function keys(o) { const r = []; for (const k in o) if (has.call(o, k)) r.push(k); return r.join(); }
for (let i = 0; i < 3; i++) { out.push(keys(near), keys(many).length, keys([1, , 3]), keys("ab"), keys(null), keys(5)); near["n" + i] = i; Object.defineProperty(near, "hidden" + i, { value: 1 }); }
function by(o, k) { return o[k]; } const odd = { 1: "one", a: 2, [sym]: 3, null: 4, 1.5: 5 }; for (let i = 0; i < 2; i++) out.push(by(odd, "a"), by(odd, "1"), by(odd, 1), by(odd, sym), by(odd, null), by(odd, 1.5), by(odd, { toString() { return "a"; } }), by("xyz", 1), by("xyz", "length"), by([7, 8], "1"), by([7], "length"), by([7], -1));
function push(a, x) { a.push(x); return a.length; } const frozen = Object.freeze([1]), grown = []; for (let i = 0; i < 40; i++) push(grown, i % 3 ? i : i + 0.5); out.push(grown.join()); try { push(frozen, 1); } catch (e) { out.push(e.name); } class Own extends Array { push(x) { return super.push(x, x); } } out.push(push(new Own(), 1));
function add(a, b) { return a + b; } for (const a of ["", "long enough to matter", "\u0105\u0119", 5, 1.5, -7, null, true]) for (const b of ["", "z", "\u20ac", 12345678, -0]) out.push(add(a, b), add(b, a));
const bound = add.bind(null, "b"), twice = bound.bind(null, "c"); for (let i = 0; i < 3; i++) out.push(bound(i), twice(), new (function (x) { this.x = x; }.bind(null, 4))().x);
print(out.map(String).join("|"));
"##));
}

/// @ref LLP 0024#247-numbers-and-elements — constants of bitwise operators, and comparisons of numbers that change
/// between small integers and doubles.
#[test]
fn aot_compact_calls_prefer_small_integers_ubsan() {
    let src = large(r##"
const out = [], show = v => Object.is(v, -0) ? "-0" : typeof v + ":" + String(v);
function bits(x) { return [x & 4294967168, x | 4294901760, x ^ 3000000000, x & 0.5, x | 1e400, x ^ 1e300, 255 & x, x << 33, x >> 32.9, x >>> -1, 1 << x, 4294967295 >>> x]; }
function mask(x) { let n = x * 1.5; for (let i = 0; i < 3; i++) n = (n & 4294967280) + 0.5; return n; }
function climb(from, to, step) { let n = 0; for (let i = from; i < to; i += step) if (++n > 50) break; return n; }
function order(a, b) { a = a - 0.5; b = b * 1; return [a < b, a <= b, a > b, a >= b, b < a, a < 1, a > 268435455].map(Number).join(""); }
function fall(x, limit) { let n = 0; while (x > limit && n < 40) { x = x / 2 - 1; n++; } return show(x) + n; }
const values = [0, -0, 1, -1, 7.5, 1.5, 268435455, 268435456, -268435456, -268435457, 2 ** 31, 2 ** 40, NaN, Infinity, "5", "x", null, undefined, { valueOf() { return 3; } }, 5n];
for (const a of values) {
    for (const f of [bits, mask]) try { out.push([f(a)].flat().map(show).join()); } catch (e) { out.push(e.name); }
    for (const b of values) for (const f of [order, fall, (x, y) => climb(x, y, 1), (x, y) => climb(x, y, 0.5), (x, y) => climb(x, y, y)]) try { out.push(f(a, b)); } catch (e) { out.push(e.name); }
}
print(out.join("|"));
"##);
    let c = ibex_aot::emit_c_module(&compile_js(&src)).unwrap();
    assert!(c.contains(&format!("{}u", ((-128i32 << 3) | 4) as u32)), "the mask is no small integer");
    super::in_op::check_parity("compact_small", &src);
}

/// @ref LLP 0024#243-which-functions-and-modules — `super(...)` keeps the object, the arguments, `new.target`
/// and the errors of the interpreter for every kind of parent.
#[test]
fn aot_compact_calls_construct_derived_classes_ubsan() {
    let src = large(r##"
const out = [];
class Base { constructor(a, b) { this.a = a; this.b = b; this.n = arguments.length; } who() { return "base" + this.a; } }
class Mid extends Base { constructor(a, b) { super(a, b); this.mid = a + 1; } who() { return "mid" + super.who(); } }
class Leaf extends Mid { field = this.a * 2; constructor(a, b, ...more) { super(a, b); this.more = more.length; } }
class Implicit extends Leaf {}
class Wide extends Base { constructor(...list) { const kept = [list.length, {}]; super(...list, kept, 1.5, 2, 3); this.kept = this.b === kept || list.length > 1; } }
class Nested extends Mid { constructor(n) { super(n > 0 ? new Nested(n - 1) : new Told(n), new.target === undefined); } }
class Inner extends Mid { constructor(n) { super(n > 0 ? new Inner(n - 1) : new Tells(n), { n }); } }
class Told { constructor(n) { this.n = n; this.told = new.target.name; } }
class Tells extends Told { constructor(n) { super(n); } }
class Passes extends Tells { constructor(n) { super(new Tells(n).n + 1); } }
class Silent extends Passes {}
class Gives extends Base { constructor(v) { super(1); return v; } }
class Takes extends Gives { constructor(v) { super(v); this.taken = true; } }
class Never extends Base { constructor(v) { try { if (v) return v; } catch (e) { out.push("caught"); } } }
class Twice extends Base { constructor() { super(); super(); } }
class Early extends Base { constructor() { this.x = 1; super(); } }
class Fails extends Base { constructor(v) { super(v.a.b); } }
class Lazy extends Base { constructor(a) { const f = () => super(a, 2); f(); this.done = 1; } }
class Fault extends Error { constructor(m) { super(m); this.name = "Fault"; this.size = m.length; } }
class Deep extends Fault { constructor(m) { super(m + "!"); } }
class Dict extends Map { constructor(...a) { super(...a); this.extra = this.size; } }
class List extends Array { constructor(n) { super(n); this.tag = "list"; } }
class Empty extends Map {}
function Old(a) { this.old = a; if (a > 2) return { a }; } class Newer extends Old { constructor(a) { super(a * 2); this.newer = 1; } }
class Changed extends Base { constructor(a) { super(a, a); } }
const bound = Old.bind(null, 7), seen = new Proxy(Told, { construct(t, args, nt) { return { args: args.length, nt: nt.name }; } });
const show = o => { const s = []; for (const k in o) s.push(k + ":" + (o[k] !== null && typeof o[k] === "object" ? show(o[k]) : o[k])); return "{" + s.join() + "}"; };
const attempt = f => { try { return show(f()); } catch (e) { return e.name + ": " + e.message; } };
function made(i) { return new Deep("deep" + i); }
function round(i) {
    for (const o of [new Mid(i, 1), new Leaf(i, 1, 2, 3, 4), new Implicit(i), new Implicit(i, 1.5, 2), new Wide(), new Wide(i), new Wide(1, 2, 3, 4, 5, 6)]) out.push(show(o), o.who(), o.constructor.name);
    out.push(show(new Inner(i % 3)), show(new Passes(i)), show(new Silent(i)), show(Reflect.construct(Tells, [i], Silent)), show(Reflect.construct(Mid, [i], Dict)));
    for (const v of [undefined, 1, null, "s", { v: 1 }, [i]]) out.push(attempt(() => new Gives(v)), attempt(() => new Takes(v)), attempt(() => new Never(v)));
    out.push(attempt(() => new Twice()), attempt(() => new Early()), attempt(() => new Fails({ a: null })), attempt(() => new Fails({ a: { b: i } })), attempt(() => new Lazy(i)), attempt(() => Mid(1)), attempt(() => new Nested(1)));
    const e = made(i), d = new Dict([[1, 2], [3, i]]), l = new List(i);
    out.push(e.stack, e.size, e instanceof Fault, e instanceof Error, d.size, d.extra, d.get(3), d instanceof Dict, l.length, l.tag, new Empty().size, new Empty([[1, 2]]).size, new Newer(i).old, new Newer(i).newer);
    for (const parent of [Base, Told, Old, Map, bound, seen, () => 1, null, class { constructor(a) { this.last = a; } }]) { Object.setPrototypeOf(Changed, parent); out.push(attempt(() => new Changed(i))); }
}
for (let i = 0; i < 5; i++) round(i);
print(out.join("\n"));
"##);
    let c = ibex_aot::emit_c_module(&compile_js(&src)).unwrap();
    assert!(c.contains("S[-1].v, 412u") && c.contains("S[-1].v, 413u"), "derived constructors still need a frame");
    super::in_op::check_parity("compact_derived", &src);
}

/// @ref LLP 0024#243-which-functions-and-modules — bodies and drivers of async functions keep the order of jobs, the
/// stack traces and the fuel, for promises, thenables and values, also under GC stress and in steps.
#[test]
fn aot_compact_calls_run_async_functions_ubsan() {
    let src = large(r##"
const out = [], show = v => Array.isArray(v) ? "[" + v.map(show).join() + "]" : v instanceof Error ? v.stack : typeof v + ":" + String(v);
const later = v => new Promise(r => Promise.resolve().then(() => r(v))), then = v => ({ then(ok, no) { out.push("then" + v); if (v < 0) no(new RangeError("t" + v)); else ok(v + 1); } });
async function plain(x) { return x; }
async function adds(a, b) { const x = await a, y = await b; return x + y; }
async function loops(n) { let s = 0.5; for (let i = 0; i < n; i++) { s += await later(i); if (i % 3 === 2) s += await then(i); else s = await s; } return s; }
async function fails(x) { await null; if (x > 1) throw new TypeError("late" + x); return x; }
async function guards(x) { try { return await fails(x); } catch (e) { return e; } finally { out.push("finally" + x); if (x === 3) await then(x); } }
async function nested(d) { return d === 0 ? null.x : d + await nested(d - 1); }
async function wide(a, b = a + 1, { c = 3 } = {}, d, e, f) { const all = [a, b, c, d, e, f]; await null; all.push(await a, this === undefined); return all; }
async function* numbers(n) { try { for (let i = 0; i < n; i++) yield await later(i); } finally { out.push("closed"); } }
async function iterates(n) { let s = ""; for await (const x of numbers(n)) { if (x === 4) break; s += x; } for await (const x of [1, later(2), then(3)]) s += x; return s; }
class Box { constructor(v) { this.v = v; } async get(k) { await null; return this.v + k; } static async of(v) { return new this(await v); } }
const arrow = async (x, ...rest) => { const t = await x; return [t, rest.length, await adds(t, 1)]; };
const jobs = i => [plain(i), plain(later(i)), plain(then(i)), adds(later(i), then(i)), adds("a", i), loops(i), fails(i), guards(i), nested(i), wide(i), wide(i, 2, {}, 4, 5, 6), iterates(i), Box.of(i).then(b => b.get(1)), arrow(i, 1, 2), adds(then(-i - 1), 1), adds(Promise.reject(i), 1)];
async function main() {
    for (let i = 0; i < 6; i++) {
        for (const r of await Promise.allSettled(jobs(i))) out.push(r.status + "=" + show(r.status === "fulfilled" ? r.value : r.reason));
        out.push(show(await Promise.all([later(i), then(i), i])), show(await Promise.race([later(i), plain(9)])));
    }
    return out.length;
}
main().then(n => print(n + "\n" + out.join("\n")), e => print("failed " + e.stack));
"##);
    let c = ibex_aot::emit_c_module(&compile_js(&src)).unwrap();
    assert!(c.lines().any(|line| line.contains("ln_builtin(S") && line.contains(", 572u, ")), "the drivers are not compact");
    super::in_op::check_parity("compact_async", &src);
}

/// @ref LLP 0024#2412-direct-constructors-module-getters-and-fast-paths — direct constructors, `join`, `localeCompare`,
/// `for-in` shape checks, direct number packing, constant bitmasks and planned exact loops with slow-path bails.
#[test]
fn aot_compact_calls_fast_helpers_and_planned_loops_ubsan() {
    let src = large(r##"
function Node(tag, flags, val, next) {
    this.tag = tag; this.flags = flags; this.val = val; this.next = next;
    this.a = 1; this.b = 2; this.c = 3; this.d = 4;
}
const out = [];
let head = null;
for (let i = 0; i < 40; i++) head = new Node(i & 3, (i & 1) ? 0x80000 : 0x40000, i * 0.5, head);
head.next.next.extra = 99;
function walk(n) {
    let acc = null, sum = 0;
    while (n !== null) {
        if ((n.flags & 0x80000) !== 0) { sum += n.tag; }
        else if ((n.flags & 0x40000) !== 0) { sum += n.tag + 1; }
        if (!Object.is(n.val, 1.5)) {
            if (acc === null) acc = [n.val]; else acc.push(n.val);
        }
        n = n.next;
    }
    return [sum, acc ? acc.length : 0];
}
for (let r = 0; r < 6; r++) out.push(walk(head).join(":"));
function treeWalk(root) {
    const stack = [];
    let cur = root, total = 0;
    while (cur) {
        total += cur.v;
        for (let i = 0; i < cur.ch.length; i++) stack.push(cur.ch[i]);
        cur = stack.pop();
    }
    return total;
}
const tree = { v: 1, ch: [{ v: 2, ch: [{ v: 4, ch: [] }, { v: 5, ch: [] }] }, { v: 3, ch: [] }] };
for (let r = 0; r < 6; r++) out.push(treeWalk(tree));
const longArr = [];
for (let i = 0; i < 1100; i++) longArr.push(i % 7 === 0 ? null : i % 5 === 0 ? undefined : "x" + (i & 15));
out.push(longArr.join(",").length, longArr.join("").length, ["a", "b", "c"].join("--"), [1, 2, 3].join());
out.push("abc".localeCompare("abd"), "abd".localeCompare("abc"), "abc".localeCompare("abc"), "a".localeCompare("é"));
const flat = { x: 1, y: 2, z: 3 };
let ks = "";
for (const k in flat) if (Object.prototype.hasOwnProperty.call(flat, k)) ks += k + flat[k];
for (const k of Object.keys(flat)) if (Object.prototype.hasOwnProperty.call(flat, k)) ks += k + flat[k];
const ok = Object.keys(flat);
let prevK;
for (let i = 0; i < ok.length; i++) {
    const curK = ok[i];
    if (i > 0) ks += "|" + prevK + flat[prevK];
    prevK = curK;
}
out.push(ks);
function Six(a, b, c, d, e, f) { this.a = a; this.b = b; this.c = c; this.d = d; this.e = e; this.f = f; }
const six = [];
for (let i = 0; i < 6; i++) six.push(new Six(i, i + 1, i + 2, i + 3, i + 4, i + 5));
out.push(six.map(s => s.a + s.f).join(","));
function innerBoom(o) { if (o.fail) throw new Error("way-boom"); return o.x + o.y; }
function outerWay(o) { return innerBoom(o); }
let wayErr = "";
for (let i = 0; i < 4; i++) {
    try { out.push(outerWay({ x: i, y: i + 1, fail: i === 3 })); }
    catch (e) { wayErr = e.stack.split("\n").slice(0, 3).join("|"); }
}
out.push(wayErr);
const edge = [-268435456, 268435455, 268435456, -0.0, NaN, 1.5, 0x3fffffff];
out.push(edge.map(v => Object.is(v + 0, -0) ? "-0" : String(v + 0)).join(","));
out.push(edge.map(v => (v & 0x80000) + ":" + (v & 0x3fffffff)).join(","));
print(out.join("\n"));
"##);
    super::in_op::check_parity("compact_fast_helpers", &src);
}
