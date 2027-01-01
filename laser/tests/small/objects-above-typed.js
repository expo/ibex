"use strict";
// An object that inherits from a typed array: that decides about every number, also about those that it has no element for, and nothing is made. Node converts a value that is written there, so all values are numbers.
Object.prototype[7] = "no"; Object.prototype["-0"] = "no";
const t = new Uint8Array(3), big = new BigInt64Array(2);
class A { constructor() { this.a = 1; } }
class B extends A { constructor(n) { super(); this.b = n; } }
const makers = {
  created: (p) => Object.create(p), literal: (p) => Object.setPrototypeOf({ a: 1, b: 2 }, p), proto: (p) => ({ __proto__: p, a: 1 }), list: (p) => Object.setPrototypeOf([], p), filled: (p) => Object.setPrototypeOf([1, 2], p),
  twice: (p) => Object.create(Object.create(p)), fn: (p) => Object.setPrototypeOf(function () {}, p), arrow: (p) => Object.setPrototypeOf(() => 1, p), record: (p) => Object.setPrototypeOf(new B(1), p), map: (p) => Object.setPrototypeOf(new Map(), p),
  far: (p) => { const o = {}; for (let i = 0; i < 40; i++) o["k" + i] = i; return Object.setPrototypeOf(o, p); }, error: (p) => Object.setPrototypeOf(new Error("e"), p), made: (p) => { function F() { this.x = 1; } F.prototype = p; return new F(); },
};
const names = ["-0", "-1", "1.5", 9, -1, 1.5, "7", "NaN", "Infinity", "-Infinity", "1e3", "1000", "+1", "01", "x", "1e+30", 1e30, "", "length2"];
const what = (o, k) => { const d = Object.getOwnPropertyDescriptor(o, k); return d ? "own:" + String(d.value) : "none"; };
for (const m of Object.keys(makers)) for (const p of [t]) {
  const l = [];
  for (const k of names) {
    const o = makers[m](p); let r;
    if (m === "filled" && (k === 9)) continue;
    try { r = String(o[k]) + "," + (k in o); } catch (e) { r = e.name; }
    try { o[k] = 9; r += ",put"; } catch (e) { r += "," + e.name; }
    r += "," + what(o, k);
    try { o[k] = 8; r += ",again"; } catch (e) { r += "," + e.name; }
    r += "," + what(o, k) + "," + String(o[k]) + "," + (delete o[k]);
    l.push(String(k) + ":" + r);
  }
  console.log(m, l.join(" "));
}
// names that stand in the program
const f = (o) => { o["-0"] = 1; o.NaN = 2; o.Infinity = 3; o["5"] = 4; o.y = 5; return Object.getOwnPropertyNames(o).join(); };
for (const m of Object.keys(makers)) { const g = makers[m](t); console.log(m, f(g).slice(-30)); }
for (let i = 0; i < 3; i++) console.log(f(Object.create(t)), f({ q: 1 }), f(Object.create({ z: 1 })));
// What is remembered about a name that nothing has must not hold for one that a typed array forbids
const up = {}; const o1 = Object.create(up), o2 = Object.create(up); o1["-5"] = 1; Object.setPrototypeOf(up, t); o2["-5"] = 1; console.log(Object.keys(o1), Object.keys(o2)); Object.setPrototypeOf(up, null); o2["-5"] = 1; console.log(Object.keys(o2));
delete Object.prototype[7]; delete Object.prototype["-0"];
// The first object of a kind that comes to a place in the interpreter
function F() { this.x = 1; } F.prototype = t; const g = (o) => { o.NaN = 2; return Object.getOwnPropertyNames(o).join(); };
function H() { this.NaN = 1; } H.prototype = t; class T extends Uint8Array { constructor() { super(2); this.NaN = 1; this["-0"] = 2; this.z = 3; } }
console.log(g(new F()), g(new F()), Object.getOwnPropertyNames(new H()).join(), Object.getOwnPropertyNames(new T()).join());
