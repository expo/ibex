"use strict";
// An object of a compiled program gets another form when something doesn't fit: it lies elsewhere then. Whoever had it before has to have the same one.
const say = (...l) => console.log(...l.map(x => typeof x === "object" && x !== null ? JSON.stringify(x) : String(x)));
class P { constructor(n) { this.n = n; this.m = n + 1; } get me() { return this; } same(o) { return this === o; } }
class Q extends P { constructor(n) { super(n); this.q = [n]; } }
const all = [];
for (let i = 0; i < 6; i++) {
  const o = i & 1 ? new Q(i) : new P(i), l = [1, 2, i], e = new Error("e" + i), f = { a: 1, b: { c: i } };
  const above = Object.create(o), aboveList = Object.create(l), aboveError = Object.create(e), aboveF = Object.create(f), w = new WeakMap([[o, 1], [l, 2], [e, 3], [f, 4]]);
  let who, whoAbove;
  Object.defineProperty(e, "name", { get() { who = this === e; whoAbove = this === aboveError; return "N" + i; }, configurable: true });
  delete o.n; Object.defineProperty(l, 0, { get() { return this === l; } }); delete f.a; o[Symbol.iterator] = 1;
  say("above", Object.getPrototypeOf(above) === o, Object.getPrototypeOf(aboveList) === l, Object.getPrototypeOf(aboveError) === e, Object.getPrototypeOf(aboveF) === f, o.isPrototypeOf(above), l.isPrototypeOf(aboveList));
  say("this", o.me === o, above.me === above, o.same(o), l[0], aboveList[0], w.get(o), w.get(l), w.get(e), w.get(f));
  for (const [x, up] of [[above, o], [aboveList, l], [aboveError, e], [aboveF, f]]) {
    Object.freeze(x);
    let t; try { t = Object.setPrototypeOf(x, up) === x; } catch (q) { t = q.message; }
    say("again", t, Reflect.setPrototypeOf(x, up), Reflect.setPrototypeOf(x, {}), Object.getPrototypeOf(x) === up);
  }
  say("found", [o, l, e, f].indexOf(f), new Set([o, o, l, e, f, f]).size, [o].includes(o), Object.is(o, above.me === above && o.me));
  try { Object.setPrototypeOf(o, above); } catch (q) { say(q.name); }
  try { Object.setPrototypeOf(l, aboveList); } catch (q) { say(q.name); }
  const p = new Proxy(o, { getPrototypeOf: t => t === o ? Object.getPrototypeOf(t) : null, get: (t, k, r) => k === "it" ? t === o && r === p : Reflect.get(t, k, r) });
  say("proxy", p.it, p.me === p, Object.getPrototypeOf(p) === Object.getPrototypeOf(o));
  const s = {}; Reflect.set(o, "me2", 5, s); Reflect.set(Object.create({ set x(v) { s.got = this === o; } }), "x", 1, o); say("set", s);
  Object.seal(o); Object.freeze(f); all.push(o, l, e, f);
}
say("kept", all.length, all.every((x, i) => all.indexOf(x) === i), Object.isSealed(all[0]), Object.isFrozen(all[3]));
// What is no object, and an error whose stack is written on something else.
const got = f => { try { return String(f()); } catch (q) { return q.name; } };
for (const x of ["abc", 5, true, Symbol("s"), 10n]) say("delete", got(() => delete x[0]), got(() => delete x.length), got(() => delete x.foo), got(() => { x.foo = 1; return x.foo; }), got(() => { x[0] = 1; return x[0]; }));
for (const x of [null, undefined]) say("nothing", got(() => delete x.foo), got(() => { x.foo = 1; }), got(() => x.foo));
{
  const e = new Error("mine"), to = {}; Object.setPrototypeOf(e, { name: "Error" });
  const t = Reflect.set(e, "message", "other", to); say("other", t, to.message, e.message);
  const f = () => {}; Reflect.set(f, "extra", 1, to); say(to.extra, f.extra, Object.keys(to).join());
}
// The same rules once more change nothing, and that is allowed, also for what can't change. Through a typed array above: only the numbers of its own elements lead anywhere.
{
  const s = new String("häy"), f = Object.freeze([1, 2]), c = class K { static a = 1; }, F = () => {}, g = function () {}; Object.freeze(g);
  say("again", Reflect.defineProperty(s, "length", { value: 3 }), Reflect.defineProperty(s, "length", { value: 4 }), Reflect.defineProperty(s, 0, { value: "h", writable: false }), Reflect.defineProperty(s, 1, { value: "x" }), Reflect.defineProperty(s, 5, { value: 5 }), s.length, s[1], s[5]);
  say("again", Reflect.defineProperty(f, 0, { value: 1 }), Reflect.defineProperty(f, 0, { value: 2 }), Reflect.defineProperty(f, "length", { value: 2, writable: false }), Reflect.defineProperty(f, "length", { value: 1 }), Reflect.defineProperty(c, "prototype", { value: c.prototype }), Reflect.defineProperty(c, "prototype", { value: {} }));
  say("again", Reflect.defineProperty(F, "name", { value: "G" }), F.name, Reflect.defineProperty(g, "name", { value: "g" }), Reflect.defineProperty(g, "name", { value: "h" }), Reflect.defineProperty(/a/g, "lastIndex", { value: 0, enumerable: false }));
  const up = new Uint8Array([7, 8]), o = Object.create(up);
  o[0] = "text"; o[1] = 300; o[2] = 5; o["-0"] = 6; o["1.5"] = 7; o.x = 8;
  say("typed", Object.keys(o).join(), o[0], o[1], o[2], 2 in o, up.join(), Reflect.set(o, 5, 1), Reflect.set(up, 0, 9, o), o[0], up[0], Reflect.set(up, 7, 1, up), Reflect.set(up, 7, 1, {}));
}
