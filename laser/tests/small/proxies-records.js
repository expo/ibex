"use strict";
// Reflect.set and Reflect.get in traps, and directly, on what the program makes itself: records, instances of classes, dictionaries. Such objects have a fixed place for each property,
// which can hold another kind of value, be deleted, frozen, or hidden by an accessor further up.
const SEED = 1, WORLDS = 60; //# seeds
let seed = 7; const rnd = (n) => { seed = (Math.imul(seed, 1103515245) + 12345) >>> 0; return (seed >>> 8) % n; }, pick = (l) => l[rnd(l.length)];
class Base { constructor(x) { this.x = x; this.name = "base"; } get twice() { return this.x * 2; } set twice(v) { this.x = v / 2; } }
class More extends Base { #p = 1; constructor(x) { super(x); this.y = "y"; this.list = [x]; } get y2() { return this.y; } }
class Shown { constructor() { this.a = 1; } } Object.defineProperty(Shown.prototype, "b", { value: "fixed", writable: false, configurable: true }); Object.defineProperty(Shown.prototype, "c", { set(v) { log.push("c=" + show(v) + (this === last ? " on it" : " on another")); }, configurable: true });
const log = []; let last;
const show = (x) => typeof x === "object" && x !== null ? "{" + Reflect.ownKeys(x).map((k) => String(k) + ":" + (Array.isArray(x[k]) ? "[" + x[k] + "]" : typeof x[k] === "object" ? "o" : JSON.stringify(x[k]) ?? "u")).join() + "}" : typeof x === "string" ? JSON.stringify(x) : Object.is(x, -0) ? "-0" : String(x);
const make = [() => ({ a: 1, b: 2, name: "x", list: 0 }), () => ({ a: 1.5, b: true, name: null }), () => new Base(rnd(9)), () => new More(rnd(9)), () => new Shown(), () => ({ x: undefined, y: "text", a: -1 }), () => { const o = {}; for (let i = 0; i < 4; i++) o[pick(KEYS)] = i; return o; }, () => Object.create({ a: 5, get b() { return this.a; } }), () => JSON.parse('{"a":1,"name":"json","b":[1]}')];
const KEYS = ["a", "b", "c", "x", "y", "name", "list", "twice", "y2"], values = () => pick([0, 1, -1, 2.5, -0, NaN, 1e10, "s", "", true, false, null, undefined, 4294967296]);
const watch = (o, how) => new Proxy(o, [{ get(t, k, r) { return Reflect.get(t, k, r); }, set(t, k, v, r) { return Reflect.set(t, k, v, r); } }, { set(t, k, v) { return Reflect.set(t, k, v); } }, { set(t, k, v, r) { return Reflect.set(t, k, v, r); }, defineProperty(t, k, d) { log.push("define " + k + show(d)); return Reflect.defineProperty(t, k, d); } },
  { set(t, k, v, r) { return Reflect.set(t, k, v, r); }, getOwnPropertyDescriptor(t, k) { log.push("desc " + k); return Reflect.getOwnPropertyDescriptor(t, k); } }, {}, { set(t, k, v, r) { Reflect.set(t, k, v, r); return true; }, get: Reflect.get }][how]);
const act = (o, p) => {
  const k = pick(KEYS), v = values();
  switch (rnd(12)) {
    case 0: case 1: case 2: p[k] = v; return k + "=" + show(v); case 3: return "Reflect.set " + k + " " + show(v) + " " + Reflect.set(o, k, v); case 4: return "through " + k + " " + show(v) + " " + Reflect.set(o, k, v, p); case 5: return "for another " + k + " " + Reflect.set(o, k, v, pick(all));
    case 6: return "get " + k + " " + show(Reflect.get(o, k)) + " " + show(Reflect.get(p, k)) + " " + show(Reflect.get(o, k, { x: 7, y: "z", a: 8 })); case 7: return "has " + k + " " + Reflect.has(p, k) + " " + Reflect.has(o, k); case 8: return rnd(3) ? "own " + k + " " + show(Reflect.getOwnPropertyDescriptor(p, k)) : "delete " + k + " " + Reflect.deleteProperty(p, k);
    case 9: if (rnd(8)) return "none"; Object.freeze(o); return "frozen"; case 10: if (rnd(4)) return "none"; return "define " + k + " " + Reflect.defineProperty(p, k, { value: v, writable: !!rnd(2), enumerable: true, configurable: true }); default: return "keys " + Reflect.ownKeys(p).join();
  }
};
let all = [];
for (let w = 0; w < WORLDS * 4; w++) {
  seed = SEED * 1000 + w; for (let i = 0; i < 3; i++) rnd(9); all = make.map((f) => f()); const how = rnd(6), n = rnd(make.length), o = all[n], p = watch(o, how); last = how === 1 ? o : p;
  for (let i = 0; i < 14; i++) { log.length = 0; let r; try { r = act(o, p); } catch (e) { r = e.name + ": " + e.message; } console.log(w + "." + i + " " + n + "/" + how + " " + r + " -> " + show(o) + " " + log.join("; ")); }
}
