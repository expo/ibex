use super::*;

fn large(src: &str) -> String {
    (0..320).map(|i| format!("function pad{i}(a) {{ return a + {i}; }}\n")).collect::<String>() + src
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
"#), "1");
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
"#), "200000");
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
