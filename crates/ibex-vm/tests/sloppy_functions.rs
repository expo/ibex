//! Block functions (ECMA-262 §B.3.2) and mapped arguments of non-strict code. Expected output from Node.

use ibex_compile::{CompileOptions, compile_source};
use ibex_vm::{Vm, VmConfig};

fn check(src: &str, expected: &str) {
    let options = CompileOptions { is_script: true, ..Default::default() };
    let ibc = compile_source(src, &options).expect("compile");
    for gc_stress in [false, true] {
        let mut vm = Vm::new(VmConfig { lockdown: false, ..VmConfig::default() }).expect("vm");
        vm.heap.gc_stress = gc_stress;
        vm.state.gc_stress = u32::from(gc_stress);
        vm.run_module(ibc.clone()).expect("run_module");
        let res = vm.get_global("result");
        assert_eq!(vm.format_value(res), expected, "gc_stress={gc_stress}");
    }
}

/// The block and the enclosing function have one binding each. The declaration copies the value.
#[test]
fn block_functions_have_two_bindings() {
    check(
        r#"
const log = [];
log.push(typeof g1, 'g1' in globalThis);
{ function g1() { return 1; } log.push(g1()); }
log.push(typeof g1, typeof globalThis.g1);
log.push(typeof g2);
if (false) { function g2() {} }
log.push(typeof g2, Object.hasOwn(globalThis, 'g2'));
var g3 = 'v'; { log.push(typeof g3); function g3() {} g3 = 5; log.push(g3); } log.push(typeof g3);
// Closures over loop turns.
const fns = [];
for (let i = 0; i < 3; i++) { function turn() { return i; } fns.push(() => turn()); }
log.push(fns.map(f => f()).join(''), turn());
// Assignment inside the block, before and after the declaration.
(function () { { a = 1; function a() {} log.push(typeof a); } log.push(typeof a); })();
(function () { { function a() {} a = 1; } log.push(typeof a); })();
// Recursion, parameters, arguments and nested blocks.
(function (p) { { function p() {} } log.push(typeof p); })(3);
(function () { { { function deep(n) { return n ? deep(n - 1) + 1 : 0; } } log.push(deep(4)); } log.push(deep(5)); })();
(function () { let x = 1; { { function x() {} } } log.push(x); })();
(function () { try { throw 1; } catch (e) { { function e() {} } } log.push(typeof e); })();
// Generators and async functions stay in the block.
(function () { { function* gen() {} async function as() {} } log.push(typeof gen, typeof as); })();
// Strict functions have no copy.
(function () { 'use strict'; { function s() {} } log.push(typeof s); })();
// Switch, labels and if without a block.
(function (k) { switch (k) { case 0: function c0() { return 'c0'; } case 1: log.push(typeof c0); } log.push(typeof c0); })(1);
(function (k) { switch (k) { case 0: function c1() { return 'c1'; } } log.push(typeof c1); })(0);
(function () { if (true) function yes() { return 'y'; } else function no() {} log.push(typeof yes, typeof no); })();
(function () { l: { function lab() {} break l; } log.push(typeof lab); })();
// The same name twice, and a function that a closure captured first.
(function () { const get = () => typeof w; log.push(get()); { function w() { return 1; } } { function w() { return 2; } } log.push(get(), w()); })();
(function () { const o = []; for (const v of [1, 2, 3]) { if (v > 1) { function inner() { return v; } o.push(inner); } } log.push(o.map(f => f()).join(), inner()); })();
// Direct eval.
// A generator that pauses in the block.
const it = (function* () { { yield typeof q; function q() { return 9; } yield q(); } yield q(); })();
log.push(it.next().value, it.next().value, it.next().value);
var result = log.join(' ');
"#,
        "undefined true 1 function function undefined undefined true function 5 function 012 2 number number function number 4 5 1 function undefined undefined undefined function undefined function function undefined function undefined function 2 2,3 3 function 9 9",
    );
}

/// The cases of a `switch` are one block, whose functions exist before any case runs.
#[test]
fn switch_cases_share_their_functions() {
    check(
        r#"
const log = [];
(function (k) { 'use strict'; switch (k) { case 0: function c() { return 'c'; } break; default: log.push(typeof c, c()); } })(1);
for (let i = 0; i < 4; i++) switch (i) { case 0: log.push(f()); break; case 9: function f() { return i; } break; default: log.push(f()); }
function* g(k) { switch (yield k) { case 1: yield h(); break; case 2: function h() { return 'h' + k; } } }
const it = g(5); it.next(); log.push(it.next(1).value);
var result = log.join(' ');
"#,
        "function c 0 1 2 3 h5",
    );
}

/// A parameter and its property of `arguments` are one variable until the property is deleted,
/// frozen or redefined (ECMA-262 §10.4.4).
#[test]
fn arguments_share_their_values_with_parameters() {
    check(
        r#"
const out = [], log = (...a) => out.push(a.join(' '));
function a(x) { const r = () => x; arguments[0] = 7; return [x, r(), arguments[0]]; }
function b(x) { x = 8; return arguments[0]; }
function c(x, y) { y = 9; arguments[1] = 4; return [y, arguments.length, arguments[1]]; }
function d(x) { delete arguments[0]; arguments[0] = 5; return x; }
function e(x, x2) { x++; return arguments[0]; }
function f(x, x) { x = 3; return [arguments[0], arguments[1]]; }
function g(x) { Object.defineProperty(arguments, '0', { value: 6 }); x = 1; return [x, arguments[0]]; }
function h(x) { Object.defineProperty(arguments, '0', { writable: false }); x = 2; return [x, arguments[0]]; }
function i(x) { Object.defineProperty(arguments, '0', { get() { return 'g'; } }); x = 2; return [x, arguments[0]]; }
function j(x) { 'use strict'; arguments[0] = 7; return x; }
function k(x = 1) { arguments[0] = 7; return x; }
function l(x) { const a = arguments; (() => { a[0] = 11; })(); return x; }
function m(x) { [].push.call(arguments, 5); [].reverse.call(arguments); return [x, arguments.length, arguments[0]]; }
function n(x) { Object.freeze(arguments); x = 2; return [x, arguments[0]]; }
function o(x) { arguments[0]++; arguments[0] += 2; return x; }
function p(x) { [arguments[0]] = [21]; return x; }
function q(x) { const s = JSON.stringify(arguments); x = 'z'; return s + JSON.stringify(arguments) + Object.values(arguments); }
function s(x) { x = 5; return [...arguments].join() + [].slice.call(arguments).join(); }
function t(x) { function x() {} return typeof arguments[0]; }
function u(x) { var x = 12; return arguments[0]; }
function v(x) { with_(arguments); return x; } function with_(a) { a[0] = 'w'; }
function w(x) { const r = x + (arguments[0] = 1, x); return r; }
log(a(3)); log(b(3)); log(c(1), c(1, 2)); log(d(1)); log(e(1)); log(f(1, 2)); log(g(1)); log(h(1)); log(i(1)); log(j(1)); log(k(1)); log(l(1)); log(m(1)); log(n(1)); log(o(1)); log(p(1)); log(q(1)); log(s(1)); log(t(1)); log(u(1)); log(v(1)); log(w(5));
const lg = log;
function a1(x) { const f = [].shift.call(arguments); return [f, x, arguments.length, arguments[0]]; }
function a2(x, y) { x = x || 'd'; let s = 0; for (let i = 0; i < arguments.length; i++) s += arguments[i]; return s + x; }
function a3(x) { const g = () => { x = 9; }; g(); return arguments[0]; }
function* a4(x) { yield x; arguments[0] = 'q'; yield x; x = 'r'; yield arguments[0]; }
function a5(x, y, z) { [].splice.call(arguments, 0, 1); return [x, y, z, arguments.length]; }
function a6(x) { Object.defineProperty(arguments, '0', { value: 6, writable: false }); x = 1; return [x, arguments[0]]; }
function a7(x) { Object.seal(arguments); arguments[0] = 3; const d = delete arguments[0]; x++; return [x, d, arguments[0]]; }
function a8(x) { arguments.length = 0; arguments[0] = 8; return [x, arguments.length]; }
function a9(x) { x = 1; return Object.getOwnPropertyDescriptor(arguments, '0').value + Reflect.ownKeys(arguments).map(String).join(); }
function b1(x) { arguments = 5; x = 2; return [x, arguments]; }
function b4(x) { x += 1; x++; ++x; return [x, arguments[0], typeof x]; }
function b5(x) { for (x of [1, 2, 3]); return arguments[0]; }
function b6(x) { ({ x } = { x: 'd' }); return arguments[0]; }
function b7(x) { x = 0; for (; x < 5; x++); return arguments[0]; }
function b8(x) { const keep = arguments; return { get: () => x, set: (v) => { keep[0] = v; }, w: (v) => { x = v; return keep[0]; } }; }
function b9(x) { return Reflect.set(arguments, '0', 12) && x; }
function c1(x) { Object.assign(arguments, { 0: 13 }); return x; }
function c2(x) { arguments[0] = undefined; return [x, 0 in arguments]; }
function c4(x) { x = 1.5; const a = arguments[0]; x = { v: 1 }; return [a, arguments[0].v]; }
function c5(x) { try { arguments[0] = 7; throw x; } catch (e) { return e; } }
async function c7(x) { await 0; arguments[0] = 'as'; return x; }
function c8(x) { delete arguments[0]; x = 5; return [x, 0 in arguments, arguments.length]; }
class K { static m(x) { arguments[0] = 1; return x; } }
const ob = { m(x) { arguments[0] = 1; return x; }, set s(x) { arguments[0] = 3; this._ = x; } };
lg(a1(1, 2), a1()); lg(a2(1, 2), a2('', 'b')); lg(a3(1), a3()); lg([...a4(1)]); lg(a5(1, 2, 3)); lg(a6(1)); lg(a7(1)); lg(a8(1)); lg(a9(7)); lg(b1(1));
lg(b4(1), b4()); lg(b5(0)); lg(b6(0)); lg(b7(1)); { const o = b8(1); o.set(5); lg(o.get(), o.w(6), o.get()); } lg(b9(1)); lg(c1(1)); lg(c2(1)); lg(c4(1)); lg(c5(1)); lg(c8(1)); lg(K.m(5), ob.m(5), (ob.s = 9, ob._));
let hot = 0; function hh(a, b) { a = a | 0; hot += arguments[0] + b; } for (let i = 0; i < 3000; i++) hh(i + 0.5, 1); lg(hot);
let hot2 = 0; function hi(a) { bump(arguments); hot2 += a; } function bump(r) { r[0]++; } for (let i = 0; i < 3000; i++) hi(i); lg(hot2);
var result = out.join('\n');
"#,
        "\
7,7,7\n\
8\n\
9,1,4 4,2,4\n\
1\n\
2\n\
1,3\n\
1,1\n\
2,1\n\
2,g\n\
1\n\
1\n\
11\n\
5,2,5\n\
2,1\n\
4\n\
21\n\
{\"0\":1}{\"0\":\"z\"}z\n\
55\n\
function\n\
12\n\
w\n\
6\n\
1,2,1,2 ,,0,\n\
4 0dbd\n\
9 \n\
1,q,r\n\
2,3,3,2\n\
1,6\n\
4,false,4\n\
8,0\n\
10,length,callee,Symbol(Symbol.iterator)\n\
2,5\n\
4,4,number NaN,,number\n\
3\n\
d\n\
5\n\
5 6 6\n\
12\n\
13\n\
,true\n\
1.5,1\n\
7\n\
5,false,1\n\
5 1 3\n\
4501500\n\
4501500",
    );
}

#[test]
fn sloppy_arguments_escape_flow_preserves_observable_links() {
    check(
        r#"
function mut(a) { a[0] = 99; return a[0] + a[1]; }
function sum3(a, b, c) { return a + b + c; }

// Unlinked fast cases (no parameter write and no parameter read after escape).
function fwd(a, b, c) { if (a < 0) return b; return sum3.apply(this, arguments); }
function beforeEscape(a, b) { return a + mut(arguments); }

// Must-stay-linked soundness cases.
function readAfterEscape(a, b) { mut(arguments); return a; }
function writeBeforeEscape(a, b) { a = 50; return sum3.apply(this, arguments); }
function loopCarriedEscape(a, b) {
  let s = 0;
  for (let i = 0; i < 2; i++) {
    if (i === 1) s += a;
    mut(arguments);
  }
  return s;
}
function finallyAfterReturnEscape(a, b) {
  let seen = 0;
  try {
    if (a > 0) return mut(arguments);
  } finally {
    seen = a;
  }
  return seen;
}
let finSeen = 0;
function finallyAfterReturnEscapeCheck(a, b) {
  try {
    if (a > 0) return mut(arguments);
  } finally {
    finSeen = a;
  }
}
function catchAfterThrowEscape(a, b) {
  try {
    throw mut(arguments);
  } catch (e) {
    return a + e;
  }
}
function innerReadsParam(a, b) {
  const r = () => a;
  mut(arguments);
  return r();
}
function sameExprReadAfterEscape(a, b) {
  return [mut(arguments), a].join(':');
}
function switchFallthroughEscape(a, b) {
  switch (a) {
    case 1: mut(arguments);
    case 2: return a;
  }
  return -1;
}
function catchParamDefaultRead(a) {
  try { mut(arguments); throw {}; } catch ({ x = a }) { return x; }
}
function catchParamComputedKey(a) {
  try { mut(arguments); throw { 1: "old", 99: "new" }; } catch ({ [a]: x }) { return x; }
}
function catchParamDefaultEscape(a) {
  try { throw {}; } catch ({ x = mut(arguments) }) { return a; }
}
function setArg1() { this[1] = 77; }
function taggedTemplateEscapeWithLaterEscape(fn, b) {
  arguments[0]`x`;
  const r = b;
  if (r === 0) mut(arguments);
  return r;
}
function taggedTemplateEscapeOnly(fn, b) {
  arguments[0]`x`;
  return b;
}
function parenChainCallWithLaterEscape(fn, b) {
  (arguments?.[0])();
  const r = b;
  if (r === 0) mut(arguments);
  return r;
}
function parenChainCallOnly(fn, b) {
  (arguments?.[0])();
  return b;
}
function mutArg1(a) { a[1] = 98; }
function optCallComputedIndex(a, b, c) {
  mutArg1(arguments);
  return String(arguments[b]?.());
}
function parenOptCallComputedIndex(a, b, c) {
  mutArg1(arguments);
  return String((arguments?.[b])());
}
function deleteOptChainArg(a) {
  delete (arguments?.[0]);
  if (a === 0) mut(arguments);
  return a;
}
const rFin = finallyAfterReturnEscapeCheck(1, 2);
var result = [
  fwd(1, 2, 3),
  fwd(-1, 7, 3),
  beforeEscape(1, 2),
  readAfterEscape(1, 2),
  writeBeforeEscape(1, 2, 3),
  loopCarriedEscape(1, 2),
  finallyAfterReturnEscape(1, 2),
  rFin,
  finSeen,
  catchAfterThrowEscape(1, 2),
  innerReadsParam(1, 2),
  sameExprReadAfterEscape(1, 2),
  switchFallthroughEscape(1, 2),
  catchParamDefaultRead(1),
  catchParamComputedKey(1),
  catchParamDefaultEscape(1),
  taggedTemplateEscapeWithLaterEscape(setArg1, 2),
  taggedTemplateEscapeOnly(setArg1, 2),
  parenChainCallWithLaterEscape(setArg1, 2),
  parenChainCallOnly(setArg1, 2),
  optCallComputedIndex(1, 2, () => "c"),
  (() => { try { return parenOptCallComputedIndex(1, 2, () => "c"); } catch (e) { return e.name; } })(),
  deleteOptChainArg(1),
].join(' ');
"#,
        "6 7 102 99 55 99 101 101 99 200 99 101:99 99 99 new 99 77 77 77 77 undefined TypeError 1",
    );
}
