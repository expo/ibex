// A class field that covers a setter of the class above it, deleted and then written again: the setter is called.
"use strict";
let calls = 0; const seen = [];
class Base { set opt(v) { calls++; seen.push(v); } get opt() { return "above"; } set only(v) { calls += 100; } }
class Sub extends Base { opt = 10; only = 1; other = 2; }
const setI = (o, k, v) => { o[k] = v; }, set = (o, v) => { o.opt = v; }, setOnly = (o, v) => { o.only = v; }, get = (o) => o.opt;
const a = new Sub(), b = { opt: 1, only: 2 }, c = { opt: "x", only: "y", z: 1 };
for (let i = 0; i < 5; i++) for (const o of [a, b, c]) { setI(o, "opt", i); set(o, i + 1); setOnly(o, i); get(o); setI(o, "only", i); }
console.log(calls, a.opt, a.only, Object.keys(a).join());
delete a.opt; delete a.only; console.log(get(a), Object.keys(a).join());
setI(a, "opt", 5); console.log(calls, get(a), Object.keys(a).join());
set(a, 6); console.log(calls, get(a), seen.join(), Object.keys(a).join());
setOnly(a, 7); setI(a, "only", 8); console.log(calls, a.only, Object.keys(a).join());
const d = new Sub(); set(d, 3); setI(d, "opt", 4); console.log(calls, get(d), Object.keys(d).join());
