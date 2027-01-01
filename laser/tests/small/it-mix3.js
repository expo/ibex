// random programs over all ways to go over something, with fresh getters and functions everywhere, and throws
let seed = 903 >>> 0; const rnd = n => { seed = Math.imul(seed ^ seed >>> 15, 2246822519) + 0x9e3779b9 >>> 0; seed ^= seed >>> 13; return (seed >>> 0) % n; };
const log = []; let depth = 0;
const waste = () => { const a = []; for (let i = 0; i < 6; i++) a.push({ i, s: "w" + i }, [i, { i }], () => i); return a.length; };
const thing = () => { waste(); const k = rnd(1000); return [{ k, s: "t" + k }, ["e" + k, { v: "x" + k }], ["f" + k, ["g" + k]], ["h" + k, "i" + k]][rnd(4)]; };
const boom = p => { if (rnd(p) === 0) { waste(); throw new Error("boom" + rnd(100)); } };
let risk = 60;
// a program's own iterator: everything is made anew each time that it is asked for
const own = n => { let i = 0; const it = {
    get next() { waste(); boom(risk * 3); return function (x) { waste(); boom(risk); if (i++ >= n) return { get done() { waste(); return { yes: 1 }; }, get value() { waste(); return "end" + i; } };
      const t = thing(); return rnd(2) ? { value: t, done: false } : { get done() { waste(); boom(risk * 2); return 0; }, get value() { waste(); boom(risk * 2); return t; } }; }; },
    get return() { waste(); log.push("r?"); if (rnd(4) === 0) return undefined; return function (x) { waste(); log.push("return"); boom(risk); return rnd(9) ? { value: x, done: true } : 5; }; },
    get throw() { waste(); log.push("t?"); return undefined; } };
  if (rnd(3) === 0) return { get [Symbol.iterator]() { waste(); return () => { waste(); return it; }; } };
  if (rnd(3) === 0) return new Proxy(Object.defineProperty(it, Symbol.iterator, { get() { waste(); return () => { waste(); return it; }; } }), { get(o, k, r) { waste(); return Reflect.get(o, k, r); }, getPrototypeOf(o) { waste(); return new Proxy({}, { getPrototypeOf() { waste(); return Object.prototype; } }); } });
  Object.defineProperty(it, Symbol.iterator, { get() { waste(); return function () { waste(); return this; }; } });
  if (rnd(3) === 0) Object.setPrototypeOf(it, Object.create(Iterator.prototype));
  return it; };
function* gen(n) { try { for (let i = 0; i < n; i++) { waste(); boom(risk); const t = thing(); const x = yield t; if (x !== undefined) log.push("sent"); } return thing(); } finally { waste(); log.push("fin"); boom(risk); } }
function* star(d) { const a = thing(); try { const r = yield* source(d - 1); waste(); log.push(text(r)); yield a; if (rnd(2)) yield* source(d - 1); } finally { waste(); log.push(text(a)); } }
const listy = n => { const o = { get length() { waste(); return n; } }; for (let i = 0; i < n; i++) { const t = thing(); Object.defineProperty(o, i, { get() { waste(); boom(risk * 2); return t; }, enumerable: true }); } return Array.prototype.values.call(o); };
const got = n => { const a = []; for (let i = 0; i < n; i++) { const t = thing(); if (rnd(3)) a[i] = t; else Object.defineProperty(a, i, { get() { waste(); return t; }, enumerable: true, configurable: true }); } return a; };
const list = n => { const a = []; for (let i = 0; i < n; i++) a.push(thing()); return a; };
function source(d) { waste(); const n = rnd(5);
  switch (rnd(d > 0 ? 17 : 9)) {
    case 0: return list(n); case 1: return own(n); case 2: return gen(n); case 3: return listy(n); case 4: return got(n); case 5: return new Map(list(n).map((x, i) => ["k" + i, x])); case 6: return new Set(list(n));
    case 7: return own(n + 1); case 8: return "ab\u{1F600}c".slice(0, n);
    case 9: return star(d); case 10: { const s = source(d - 1); return Iterator.from(s); }
    case 11: return Iterator.from(source(d - 1)).map((x, i) => { waste(); boom(risk); return rnd(2) ? [i, x] : x; });
    case 12: return Iterator.from(source(d - 1)).filter(x => { waste(); x = null; boom(risk); waste(); return rnd(3); });
    case 13: return Iterator.from(source(d - 1)).flatMap(() => { waste(); boom(risk); const s = source(d - 1); return typeof s === "string" ? [s] : s; });
    case 14: return Iterator.from(source(d - 1)).take({ valueOf() { waste(); return rnd(5); } });
    case 15: return Iterator.from(source(d - 1)).drop({ valueOf() { waste(); return rnd(3); } });
    default: return star(d); } }
const text = x => { waste(); return x === undefined ? "-" : typeof x === "string" ? x : JSON.stringify(x, (k, v) => v instanceof Map ? ["M", ...v] : v instanceof Set ? ["S", ...v] : typeof v === "function" ? "F" : v); };
class My extends Map { get set() { waste(); return function (k, v) { waste(); boom(risk * 2); return Map.prototype.set.call(this, k, [v]); }; } }
class MyS extends Set { get add() { waste(); return function (k) { waste(); boom(risk * 2); return Set.prototype.add.call(this, k); }; } }
class Out { constructor(...a) { waste(); this.a = a; } }
function use(d) { const s = source(d), k = rnd(30); log.push("u" + k);
  switch (k) {
    case 0: return [...s]; case 1: { const o = []; for (const x of s) { waste(); o.push(x); if (rnd(6) === 0) break; } return o; }
    case 2: { const [a, , b = thing(), ...c] = s; return [a, b, c]; } case 3: { const [a = thing(), b = thing()] = s; return [a, b]; } case 4: { const [] = s; return 0; }
    case 5: return Array.from(s); case 6: return Array.from(s, (x, i) => { waste(); boom(risk); return [i, x]; }); case 7: return Array.from.call(Out, s, x => { waste(); return x; });
    case 8: return new Map(s); case 9: return new My(s); case 10: return new Set(s); case 11: return new MyS(s); case 12: risk = 1e9; return Object.fromEntries(s);
    case 13: return Object.groupBy(s, x => { waste(); boom(risk); return "g" + rnd(3); }); case 14: return Map.groupBy(s, x => { waste(); return "g" + rnd(3); });
    case 15: return ((...a) => { waste(); return a; })(1, thing(), ...s); case 16: return new Out(thing(), ...s); case 17: { const r = []; for (const x of star2(s)) { r.push(x); if (rnd(8) === 0) break; } return r; }
    case 18: return Iterator.from(s).toArray(); case 19: return Iterator.from(s).reduce((a, x) => { waste(); boom(risk); return { a, x }; }); case 20: return Iterator.from(s).reduce((a, x) => { waste(); a = [a]; return [a, x]; }, thing());
    case 21: return Iterator.from(s).find(x => { waste(); x = 0; waste(); return rnd(4) === 0; }); case 22: return Iterator.from(s).some(x => { waste(); boom(risk); return rnd(5) === 0; }); case 23: return Iterator.from(s).every(x => { waste(); return rnd(5); });
    case 24: { const o = []; Iterator.from(s).forEach((x, i) => { waste(); boom(risk); o.push([i, x]); }); return o; }
    case 25: { const g = star2(s), o = [g.next(), g.next(thing())]; waste(); o.push(rnd(2) ? g.return(thing()) : g.next(7)); waste(); try { o.push(g.throw(thing())); } catch (e) { o.push(["thrown", e]); } o.push(g.next()); return o; }
    case 26: { const i = Iterator.from(s), o = [i.next()]; waste(); if (i.return) o.push(i.return()); waste(); o.push(i.next()); return o; }
    case 27: { const g = Iterator.from(s).flatMap(x => { waste(); const q = source(1); return typeof q === "string" ? [q, x] : q; }), o = [g.next(), g.next(), g.next()]; waste(); o.push(g.return(), g.next()); return o; }
    case 28: return Uint8Array.from(s, x => { waste(); return rnd(200); }).join(); default: { const o = {}; [o.a, o.b, ...o.c] = s; return o; } } }
function* star2(s) { const a = thing(); const r = yield* s; waste(); return [a, r]; }
for (let i = 0; i < 60; i++) { risk = [9, 25, 60, 1e9][rnd(4)]; let r; log.length = 0; try { r = "= " + text(use(rnd(4))); } catch (e) { r = "! " + (e instanceof Error ? e.name + (e.message.startsWith("boom") ? " " + e.message : "") : text(e)); } console.log(i, log.join(" "), r); }

