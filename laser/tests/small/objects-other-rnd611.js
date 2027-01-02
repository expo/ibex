"use strict";
// Random steps on objects of many kinds that inherit from each other. After each step all that can be seen of the object and of what is above it goes into a sum.
// A line of sums stands for 100 steps. To see what is behind one, set FROM and TO to its steps: then each step is printed with what there is afterwards.
const SEED = 611, STEPS = 2000, FROM = 0, TO = 0;

let seed = SEED;
const luck = n => { seed = (Math.imul(seed, 1103515245) + 12345) & 0x7fffffff; return (seed >>> 8) % n; };
const one = l => l[luck(l.length)];
let traps = "";

// ---- values, and how they are shown
const S1 = Symbol("one"), S2 = Symbol("two");
const tags = new Map();
const tag = (x, t) => { tags.set(x, t); return x; };
const G1 = tag(function () { return this === undefined ? "none" : typeof this; }, "G1"), G2 = tag(function () { return 42; }, "G2");
let last = "";
const P1 = tag(function (x) { last = "P1 " + show(x); }, "P1"), P2 = tag(function (x) { last = "P2 " + typeof this + show(x); }, "P2");
const T1 = tag({ t: 1 }, "T1"), T2 = tag([1], "T2"), T3 = tag(x => x, "T3");
const show = x => {
  if (typeof x === "number") return Object.is(x, -0) ? "-0" : "" + x;
  if (typeof x === "string") return x.length > 20 ? "long" : JSON.stringify(x);
  if (typeof x === "bigint") return x + "n";
  if (typeof x === "symbol") return x.toString();
  if (typeof x === "object" && x !== null || typeof x === "function") return tags.has(x) ? tags.get(x) : typeof x;
  return "" + x;
};
const VALUES = [0, 1, 2, 3, 7, -1, 1.5, NaN, -0, 1e10, 255, 300, "", "a", "text", "ä", "Ж", "3", true, false, null, undefined, T1, T2, T3, S1, 5n];
const KEYS = ["a", "b", "c", "d", "e", "x", "y", "length", "name", "prototype", "constructor", "message", "lastIndex", "0", "1", "2", "3", "5", "9", "20", "-0", "-1", "1.5", "4294967294", "4294967295", "toString", "size", S1, S2, Symbol.iterator, Symbol.toStringTag];
const PLAIN = ["a", "b", "c", "x", "0", "1", "2", 0, 1, 2, 3, "length", S1];

// ---- objects
class A { constructor(n) { this.a = n; this.b = "b" + n; } get c() { return this.a; } set c(x) { this.b = x; } m() { return 1; } static s = 1; static name = "own"; }
class B extends A { x = 1; #p = 5; constructor(n) { super(n); this.d = n; } get p() { return this.#p; } static t = 2; }
class C { static m() {} get length() { return 3; } }
const deep = new Set();                                 // what is behind a proxy that is behind another one: this engine asks that less often than it should (KNOWN: proxy.c)
const asks = {}; for (const n of ["get", "set", "has", "deleteProperty", "getOwnPropertyDescriptor", "defineProperty", "ownKeys", "getPrototypeOf", "setPrototypeOf", "isExtensible", "preventExtensions"])
  asks[n] = (...l) => { if (deep.has(l[0]) && (n === "isExtensible" || n === "ownKeys" || n === "getOwnPropertyDescriptor")) return Reflect[n](...l); if (n !== "isExtensible" || !traps.includes("defineProperty")) traps += n + (typeof l[1] === "string" ? l[1] : "") + ","; return Reflect[n](...l); };
const some = { get(t, k, r) { traps += "g"; return Reflect.get(t, k, r); }, has(t, k) { traps += "h"; return k in t; } };
const ready = e => { e.stack; return e; };              // Node works out its text at once, and this engine when somebody asks: then a proxy above is asked for the name
const KINDS = [
  () => ({}), () => ({ a: 1, b: 2 }), n => ({ a: n, b: "t", c: null, d: 1.5 }), () => ({ get a() { return 5; }, set a(x) { last = "a" + show(x); }, b: 1 }), () => ({ 2: "two", 0: "zero", x: 1, [S1]: 2 }),
  () => [], () => [1, 2, 3], () => [1, , 3], () => [0.5, 1.5, -2], () => ["a", "b"], () => [T1, T2], () => [true, false, null], n => new Array(n % 30), () => { const l = [1, 2]; l.a = 5; return l; }, () => Array.from({ length: 12 }, (_, i) => i * 2),
  () => function f(a, b) { return a; }, () => (a, b, c) => a, () => function* g() {}, () => async () => 1, () => ({ m(a) {} }).m, () => class { static a = 1; static b() {} }, () => class extends A {},
  n => new A(n), n => new B(n), () => new C(), n => { const b = new B(n); b.extra = 1; return b; },
  () => new Uint8Array(4), () => new Float64Array([1, 2.5]), () => new Int16Array(3), () => new BigInt64Array(2), () => new Uint8ClampedArray(2), () => new Float32Array(3),
  () => ready(new Error("e")), () => ready(new TypeError("t", { cause: 1 })), () => ready(new RangeError()),
  () => new Map([[1, 2]]), () => new Set([1]), () => new WeakMap(), () => new String("häy"), () => new Number(5), () => new Boolean(false), () => /a/g, () => new Date(5), () => new ArrayBuffer(8), () => new Map().entries(), () => [1].values(),
  () => Object.create(null), () => Object.assign(Object.create(null), { a: 1, b: 2 }), n => Object.create({ a: n, b: 1 }), () => Object.create([1, 2]), () => Object.create(new A(1)), () => Object.create(new Uint8Array(3)), () => Object.create(new String("up")),
  () => Object.freeze({ a: 1, b: 2 }), () => Object.freeze([1, 2, 3]), () => Object.seal({ a: 1, b: 2 }), () => Object.seal([1, 2, 3]), () => Object.preventExtensions({ a: 1 }), () => Object.preventExtensions([1, 2]), () => Object.freeze(new A(3)),
  () => (function () { return arguments; })(1, 2, 3), () => A.prototype.m.bind(null), () => JSON.parse('{"a":1,"b":[1,2],"c":"x"}'), () => JSON.parse('{"a":2,"b":"q","c":null,"e":4}'), () => { const o = {}; for (let i = 0; i < 12; i++) o["k" + i] = i; return o; },
  n => over(pick(n), asks), n => over(pick(n), {}), n => over(pick(n), some),
];
const behind = new Map(), base = o => { while (behind.has(o)) o = behind.get(o); return o; };
const over = (o, asked) => { if (behind.has(o)) deep.add(behind.get(o)); const p = new Proxy(o, asked); behind.set(p, o); return p; };
// Would o inherit from itself by way of a proxy? JavaScript allows it, and then each step ends when the stack does, which is somewhere else in each engine.
const round = (o, p) => { let by = o !== base(o); for (let n = 0; p !== null && n < 60; n++) { by ||= p !== base(p); p = base(p); if (p === base(o)) return by; p = Object.getPrototypeOf(p); } return false; };
const pool = []; let born = 0;
const pick = n => pool.length ? pool[n % pool.length] : {};
const make = () => { const i = luck(KINDS.length); let o; try { o = KINDS[i](luck(100)); } catch (e) { o = {}; } born++; return tag(o, "#" + born + "/" + i); };      // a prototype can forbid it
const ABOVE = new Map([[Object.prototype, "Object"], [Function.prototype, "Function"], [Array.prototype, "Array"], [Error.prototype, "Error"], [TypeError.prototype, "TypeError"], [RangeError.prototype, "RangeError"], [Map.prototype, "Map"], [Set.prototype, "Set"],
  [WeakMap.prototype, "WeakMap"], [String.prototype, "String"], [Number.prototype, "Number"], [Boolean.prototype, "Boolean"], [RegExp.prototype, "RegExp"], [Date.prototype, "Date"], [ArrayBuffer.prototype, "ArrayBuffer"], [A.prototype, "A"], [B.prototype, "B"], [C.prototype, "C"], [A, "class A"],
  ...[Uint8Array, Float64Array, Int16Array, BigInt64Array, Uint8ClampedArray, Float32Array].map(c => [c.prototype, c.name]), [Object.getPrototypeOf(new Map().entries()), "MapIt"], [Object.getPrototypeOf([].values()), "ArrayIt"],
  [Object.getPrototypeOf(function* () {}), "Gen"], [Object.getPrototypeOf(async () => 1), "Async"]]);

// ---- what can be seen of one. Object.isSealed of Node says yes to a typed array that can't get more, though its elements can be configured,
// and Object.isFrozen to a sealed list without elements and to a sealed generator, though `length` and `prototype` can be written. The `stack` of an error is a getter there
// from version 24 on. Object.freeze of a list without elements that can't get more leaves `length` as it is there.
const firm = o => !Object.hasOwn(o, "stack") && (!(Array.isArray(o) || typeof o === "function") || !["length", "prototype"].some(k => Reflect.getOwnPropertyDescriptor(o, k)?.writable));
const rule = (o, k) => {
  if (k === "stack") return "stack";
  const d = Reflect.getOwnPropertyDescriptor(o, k); if (!d) return "gone";
  return (d.enumerable ? "e" : "-") + (d.configurable ? "c" : "-") + ("value" in d ? (d.writable ? "w" : "-") + show(d.value) : "a" + show(d.get) + show(d.set));
};
// `for…in` of Node finds nothing that is behind a proxy, if the proxy isn't the object itself.
// Nor does it find numbers above a typed array.
const proxied = o => { for (let n = 0; o !== null && n < 60; n++) { const up = Object.getPrototypeOf(base(o)); if (behind.has(up) || ArrayBuffer.isView(base(o)) && (undo || !ABOVE.has(up))) return true; o = up; } return false; };
const seen = o => {
  let t = "";
  for (let n = 0; o !== null && n < 6; n++) {
    if (ABOVE.has(o)) return t + ABOVE.get(o);
    const l = Reflect.ownKeys(o); t += show(o) + (Reflect.isExtensible(o) ? "" : "!") + (firm(o) && Object.isFrozen(o) ? "F" : !ArrayBuffer.isView(o) && Object.isSealed(o) ? "S" : "") + "{";
    for (let i = 0; i < l.length && i < 40; i++) t += (typeof l[i] === "symbol" ? l[i].toString() : l[i]) + ":" + rule(o, l[i]) + " ";
    t += "} "; if (n === 0) t += Object.keys(o).length; if (n === 0 && !proxied(o)) { let c = 0; for (const k in o) { t += "," + k; if (++c > 30) break; } }
    o = Reflect.getPrototypeOf(o);
  }
  return t;
};

// ---- steps. Each is one line that meets objects of all kinds
const gets = [o => o.a, o => o.b, o => o.length, o => o.name, o => o.x, o => o[0], o => o.constructor === Object, o => o[S1], o => o.c, o => o.prototype === undefined, o => o.message, o => o.missing];
const puts = [(o, x) => { o.a = x; }, (o, x) => { o.b = x; }, (o, x) => { o.x = x; }, (o, x) => { o[0] = x; }, (o, x) => { o[1] = x; }, (o, x) => { o.d = x; }, (o, x) => { o.name = x; }, (o, x) => { o[S1] = x; }, (o, x) => { o.c = x; }, (o, x) => { o.message = x; }];
const at = (o, k) => o[k], to = (o, k, x) => { o[k] = x; }, away = (o, k) => delete o[k], is = (o, k) => k in o;
const rules = () => {
  const d = {}, w = luck(8);
  if (w < 5) { if (luck(4)) d.value = one(VALUES); if (luck(2)) d.writable = luck(2) === 1; } else if (w < 7) { if (luck(4)) d.get = one([G1, G2, undefined]); if (luck(3)) d.set = one([P1, P2, undefined]); }
  if (luck(2)) d.enumerable = luck(2) === 1; if (luck(3)) d.configurable = luck(3) > 0;
  return d;
};
// Node makes a number of what is put on a typed array under a name like "-1" also if `this` is something else. JavaScript doesn't.
// The same with a number behind the end of a typed array that is above o, or behind a proxy that is o. `under`: is there one?
const under = (o, k) => !(ArrayBuffer.isView(base(o)) && (o === base(o) || Object.hasOwn(base(o), k))) && typed(o, k);
const typed = (o, k) => { if (typeof k === "number" || typeof k === "string" && String(Number(k)) === k || k === "-0") for (let n = 0; o !== null && n < 60; n++) { o = base(o); if (ArrayBuffer.isView(o)) return true; o = Object.getPrototypeOf(o); } return false; };
// Node forgets that the elements of a sealed list can't be deleted, once another rule is given to one of them: Object.seal([1, 2]), then { writable: false } for the first, and the second can go.
const loosens = (o, k) => { const l = base(o); return Array.isArray(l) && typeof k !== "symbol" && Object.hasOwn(l, k) && k !== "length" && Object.isSealed(l); };
const LENGTHS = [0, 1, 2, 3, 5, 12, 40, 1000, 5000000, 4294967295, "2", -1, 1.5, "x", null, { valueOf() { traps += "v"; return 2; } }];
let undo = null;                                        // what has to go again from above, as a chain: a list would feel what is put on Array.prototype
const steps = [
  o => { const k = one(KEYS); return ["get", k, at(o, k)]; }, o => { const k = one(PLAIN); return ["get", k, at(o, k)]; }, o => { const i = luck(gets.length); return ["named", i, gets[i](o)]; }, o => { const i = luck(gets.length); return ["named", i, gets[i](o)]; },
  o => { const k = one(PLAIN), x = one(VALUES); if (under(o, k)) return ["under"]; to(o, k, x); return ["put", k, x]; }, o => { const k = one(KEYS), x = one(VALUES); if (under(o, k)) return ["under"]; to(o, k, x); return ["put", k, x]; }, o => { const i = luck(puts.length), x = one(VALUES); if ((i === 3 || i === 4) && under(o, 0)) return ["under"]; puts[i](o, x); return ["put named", i, x]; }, o => { const i = luck(puts.length), x = luck(9); if ((i === 3 || i === 4) && under(o, 0)) return ["under"]; puts[i](o, x); return ["put named", i, x]; },
  o => { const k = one(KEYS); return ["delete", k, away(o, k)]; }, o => { const k = one(PLAIN); return ["delete", k, away(o, k)]; },
  o => { const k = one(KEYS); return ["in", k, is(o, k)]; }, o => { const k = one(KEYS); return ["own", k, Object.prototype.hasOwnProperty.call(o, k)]; },
  o => { const k = one(KEYS), x = one(VALUES), r = pick(luck(99)); if (typed(o, k)) return ["typed"]; return ["set on", k, show(x) + show(r), Reflect.set(o, k, x, r) + seen(r)]; }, o => { const k = one(KEYS); return ["get on", k, Reflect.get(o, k, pick(luck(99)))]; }, o => { const k = one(KEYS); return ["set on 5", typed(o, k) || Reflect.set(o, k, 1, 5)]; },
  o => { const k = one(KEYS), d = rules(); if (loosens(o, k)) return ["sealed"]; return ["define", k, JSON.stringify(d, (_, x) => typeof x === "object" ? x : show(x)), Reflect.defineProperty(o, k, d)]; }, o => { const k = one(PLAIN), d = rules(); if (loosens(o, k)) return ["sealed"]; Object.defineProperty(o, k, d); return ["define", k, JSON.stringify(d, (_, x) => typeof x === "object" ? x : show(x))]; },
  o => { const p = luck(5) ? pick(luck(99)) : null; if (round(o, p)) return ["round"]; Object.setPrototypeOf(o, p); return ["proto", show(p)]; }, o => { const p = one([...ABOVE.keys()]); if (round(o, p)) return ["round"]; return ["proto", ABOVE.get(p), Reflect.setPrototypeOf(o, p)]; },
  o => { const n = one(LENGTHS); o.length = n; return ["length", show(n)]; }, o => { const d = { value: one(LENGTHS) }; if (luck(3) === 0) d.writable = false; return ["length", show(d.value), Reflect.defineProperty(o, "length", d)]; },
  o => { if (Array.isArray(o)) o.push(luck(9)); return ["push"]; }, o => { if (Array.isArray(o)) o.push(one(VALUES), one(VALUES)); return ["push 2"]; }, o => { if (Array.isArray(o) && o.length < 100) return ["pop", o.pop(), o.shift()]; return [""]; }, o => { if (Array.isArray(o) && o.length < 100) { o[o.length + luck(4)] = luck(5); } return ["far"]; },
  o => { const w = luck(9); if (ArrayBuffer.isView(base(o)) && w < 2) return ["view"]; if (w === 0 && Array.isArray(o) && o.length === 0 && !Object.isExtensible(o)) return ["empty"]; if (w === 0) Object.freeze(o); if (w === 1) Object.seal(o); if (w === 2) Object.preventExtensions(o); return ["fix", w]; },
  o => { const from = pick(luck(99)); if (Reflect.ownKeys(base(from)).some(k => under(o, k))) return ["under"]; Object.assign(o, from); return ["assign"]; }, o => { const c = { ...o }; return ["spread", Object.keys(c).length]; }, o => ["json", (JSON.stringify(o) ?? "").length], o => ["of", Object.prototype.toString.call(o)],
  () => { const p = one([Object.prototype, Array.prototype, Function.prototype, A.prototype]), k = one(["a", "x", "c", "0", "2", "missing", S1]); if (Object.hasOwn(p, k)) return ["above"]; const x = one(VALUES); if (luck(3)) Object.defineProperty(p, k, { value: x, writable: luck(3) > 0, configurable: true, enumerable: luck(2) > 0 }); else Object.defineProperty(p, k, { get: G1, set: luck(2) ? P1 : undefined, configurable: true });
    undo = { left: 5 + luck(10), p, k, next: undo }; return ["above", ABOVE.get(p), k]; },
];
const sum = (h, t) => { for (let i = 0; i < t.length; i++) h = Math.imul(h ^ t.charCodeAt(i), 16777619); return h; };

let h = 0, line = "";
for (let i = 0; i < 14; i++) pool.push(make());
for (let n = 1; n <= STEPS; n++) {
  const i = luck(pool.length); if (luck(4) === 0) { tags.delete(pool[i]); pool[i] = make(); }
  const o = pool[i], before = n >= FROM && n < TO ? seen(o) : ""; let t; traps = ""; last = "";
  try { t = one(steps)(o).map(x => typeof x === "string" ? x : show(x)).join(" "); } catch (e) { t = "throws " + (e instanceof Error ? e.name : show(e)); }
  for (let u = undo, was = null; u; u = u.next) if (--u.left === 0) { delete u.p[u.k]; if (was) was.next = u.next; else undo = u.next; } else was = u;
  t += " " + last + " " + traps; traps = "";
  try { t += seen(o); } catch (e) { t += "seen throws " + e.name; }
  t += traps; h = sum(h, t);
  if (n >= FROM && n < TO) console.log(n, before, "\n  ->", t);
  if (n % 100 === 0) { line += " " + (h >>> 0).toString(36); if (n % 1000 === 0) { console.log(n + line); line = ""; } }
}
