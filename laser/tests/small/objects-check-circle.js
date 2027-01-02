"use strict";
// A proxy that closes a circle of prototypes: whoever walks along it has to come to an end.
const said = (f) => { try { return String(f()); } catch (e) { return e.name; } };
const circle = (h) => { const a = { p: 1 }, b = {}; Object.setPrototypeOf(b, new Proxy(a, h)); Object.setPrototypeOf(a, b); return a; };
const a = circle({}); console.log(said(() => a.p), said(() => "p" in a), said(() => "missing" in a), said(() => a.missing), said(() => { a.missing = 1; return Object.hasOwn(a, "missing"); }), said(() => Reflect.has(a, Symbol.iterator)));
function F() { } console.log(said(() => a instanceof F), said(() => F.prototype.isPrototypeOf(a)), said(() => Reflect.get(a, 7)), said(() => Reflect.set(a, 7, 1)));
const h = { set() { delete h.set; return false; } }, c = circle(h); console.log(said(() => { c.x = 1; }), Object.keys(c).join()); console.log(said(() => { c.y = 1; }), said(() => "x" in c));
for (let i = 0; i < 3; i++) console.log(said(() => i in a), said(() => ["p", "q"].map((k) => k in a)));
