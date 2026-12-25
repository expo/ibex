// A non-strict store ignores a rejected assignment and otherwise does what a strict one does.
const assert = require("node:assert/strict");
const sym = Symbol("s"), log = [];
class Base { get only() { return 1; } set both(v) { this.seen = v; } }
const sealedProto = Object.freeze({locked: 1, set via(v) { this.got = v; }});
const receivers = {
  plain: () => ({a: 1}), instance: () => new Base(), empty: () => Object.create(null),
  derived: () => Object.create(sealedProto), frozen: () => Object.freeze({a: 1, set s(v) { log.push(v); }}),
  sealed: () => Object.seal({a: 1}), closed: () => Object.preventExtensions({a: 1}),
  readonly: () => Object.defineProperty({}, "a", {value: 1}), getter: () => ({get a() { return 1; }}),
  array: () => [1, 2, 3], holes: () => [1, , 3], frozenArray: () => Object.freeze([1, 2]), closedArray: () => Object.preventExtensions([1]),
  fixedLength: () => Object.defineProperty([1, 2], "length", {writable: false}),
  closure: () => function f(a) {}, arrow: () => a => a, frozenFunction: () => Object.freeze(function f() {}), klass: () => class K { static set s(v) { log.push(v); } },
  native: () => parseInt.bind(null), map: () => new Map(), set: () => new Set(), promise: () => Promise.resolve(), regexp: () => /a/g, frozenRegexp: () => Object.freeze(/a/),
  date: () => new Date(0), error: () => new Error("e"), typed: () => new Uint8Array(4), buffer: () => new ArrayBuffer(4),
  boxed: () => new String("abc"), number: () => 5, string: () => "abc", boolean: () => true, symbol: () => sym,
  refuse: () => new Proxy({}, {set() { return false; }}), accept: () => new Proxy({a: 1}, {}),
  proxyProto: () => Object.create(new Proxy({}, {set(t, k, v, r) { log.push(String(k)); return false; }})),
  array2: () => Object.setPrototypeOf([1], {set 5(v) { log.push("five"); }}), nothing: () => null, missing: () => undefined,
};
const byId = {
  a: (o, v) => o.a = v, only: (o, v) => o.only = v, both: (o, v) => o.both = v, locked: (o, v) => o.locked = v, via: (o, v) => o.via = v, s: (o, v) => o.s = v,
  length: (o, v) => o.length = v, name: (o, v) => o.name = v, prototype: (o, v) => o.prototype = v, lastIndex: (o, v) => o.lastIndex = v, message: (o, v) => o.message = v,
  added: (o, v) => o.added = v, size: (o, v) => o.size = v,
};
const keys = ["a", "only", "both", "locked", "via", "length", "name", "added", "0", "1", "5", "-1", 0, 1, 5, 70, -1, 1.5, sym, "lastIndex", {toString: () => "made"}];
const byValue = (o, k, v) => o[k] = v;
const describe = o => {
  if (o === null || typeof o !== "object" && typeof o !== "function") return String(o);
  if (typeof o === "function") void o.prototype; // Created on first use.
  return Reflect.ownKeys(o).filter(k => k !== "stack").map(k => { const d = Object.getOwnPropertyDescriptor(o, k); return [String(k), typeof d.value === "function" ? "fn" : typeof d.value === "object" && d.value ? "object" : String(d.value), d.writable, d.enumerable, d.configurable]; });
};
const strictly = {
  a: (o, v) => { "use strict"; return o.a = v; }, only: (o, v) => { "use strict"; return o.only = v; }, both: (o, v) => { "use strict"; return o.both = v; },
  locked: (o, v) => { "use strict"; return o.locked = v; }, via: (o, v) => { "use strict"; return o.via = v; }, s: (o, v) => { "use strict"; return o.s = v; },
  length: (o, v) => { "use strict"; return o.length = v; }, name: (o, v) => { "use strict"; return o.name = v; }, prototype: (o, v) => { "use strict"; return o.prototype = v; },
  lastIndex: (o, v) => { "use strict"; return o.lastIndex = v; }, message: (o, v) => { "use strict"; return o.message = v; },
  added: (o, v) => { "use strict"; return o.added = v; }, size: (o, v) => { "use strict"; return o.size = v; },
};
const strictValue = (o, k, v) => { "use strict"; return o[k] = v; };
const run = (make, store) => {
  let o, result; log.length = 0;
  // Repeat on fresh receivers so the later passes run from the cache.
  for (let i = 0; i < 4; i++) {
    o = make();
    try { result = store(o, 2); } catch (e) { result = e.name; }
    try { store(o, 2); } catch {}
  }
  return {result, own: describe(o), log: [...log], nothing: o == null};
};
let rejected = 0;
const attempt = (label, make, store, strict) => {
  const got = run(make, store), want = run(make, strict);
  if (want.result === "TypeError" && !want.nothing) { rejected++; want.result = 2; }
  assert.deepEqual(got, want, label);
};
for (const [name, make] of Object.entries(receivers)) {
  for (const [key, store] of Object.entries(byId)) attempt(name + "." + key, make, store, strictly[key]);
  for (const key of keys) attempt(name + "[" + (typeof key === "object" ? "{}" : String(key)) + "]", make, (o, v) => byValue(o, key, v), (o, v) => strictValue(o, key, v));
}
// One site that meets a writable object must still refuse a frozen one, and the reverse.
{ const put = (o, v) => { o.a = v; }, one = {a: 1}, two = Object.freeze({a: 1});
  for (let i = 0; i < 200; i++) { put(one, i); put(two, i); } assert.deepEqual([one.a, two.a], [199, 1]); }
{ function Point(x) { this.x = x; this.y = 1; } Point.prototype.z = 1; let p; for (let i = 0; i < 300; i++) p = new Point(i);
  assert.deepEqual({...p}, {x: 299, y: 1}); Object.defineProperty(Point.prototype, "x", {set(v) { this.w = v; }, configurable: true});
  p = new Point(5); assert.deepEqual({...p}, {w: 5, y: 1}); Object.defineProperty(Point.prototype, "x", {value: 0, writable: false});
  p = new Point(5); assert.deepEqual({...p}, {y: 1}); }
{ const a = []; for (let i = 0; i < 3000; i++) a[i] = i; assert.equal(a.length, 3000); a.length = 2; assert.deepEqual(a, [0, 1]); Object.freeze(a); a[2] = 1; a.length = 0; assert.deepEqual(a, [0, 1]); }
assert.throws(() => { "use strict"; Object.freeze({a: 1}).a = 2; }, TypeError);
// A direct call to a small function keeps that function's own strictness.
{ const frozen = Object.freeze({a: 1});
  function strictPut(o, k, v) { "use strict"; o[k] = v; } function strictField(o, v) { "use strict"; o.a = v; }
  function loosePut(o, k, v) { o[k] = v; } const looseField = (o, v) => { o.a = v; };
  assert.throws(() => strictPut(frozen, "a", 2), TypeError); assert.throws(() => { strictField(frozen, 2); }, TypeError);
  class Caller { static loose() { loosePut(frozen, "a", 2); looseField(frozen, 2); } static strict() { strictField(frozen, 2); } }
  Caller.loose(); assert.throws(() => Caller.strict(), TypeError);
  (() => { "use strict"; loosePut(frozen, "a", 2); looseField(frozen, 2); })(); assert.equal(frozen.a, 1); }
assert(rejected > 100, "rejected stores");
console.log("ok");
