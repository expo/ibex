// Reads and writes of a proxy from compiled code: what the handler gives, what the target must agree with, and what is thrown
const log = [], late = !!process.env.LATE; const tell = (f) => { try { return String(f()); } catch (e) { return e.constructor.name + ": " + (e instanceof TypeError ? "" : e.message); } };
class Node { constructor(n) { this.prop = "p" + n; this.value = n; this.list = [n, n + 1]; } some(f) { return this.list.some(f); } get twice() { return this.value * 2; } }
const processor = { get(t, k) { if (k === "proxyOf") return t; if (k === "root") return () => "root"; return t[k]; }, set(t, k, v) { if (t[k] === v) return true; t[k] = v; if (k === "value") log.push(v); return true; } };
const read = (d) => d.prop; const value = (d) => d.value; const twice = (d) => d.twice; const some = (d) => d.some((x) => x > 5); const at = (d, k) => d[k]; const len = (d) => d.length; const put = (d, x) => { d.value = x; return d.value; }; const putAt = (d, k, x) => { d[k] = x; }; const root = (d) => d.root();
let sum = 0; const nodes = []; for (let i = 0; i < 10; i++) nodes.push(new Proxy(new Node(i), processor));
for (let r = 0; r < 60; r++) for (const d of nodes) { if (read(d) === "p3" && value(d) > 0) sum += twice(d); sum += some(d) ? 1 : 0; sum += at(d, "value") + put(d, value(d)); putAt(d, "extra", r); sum += root(d).length; sum += at(d, "extra"); }
const list = new Proxy([1, 2, 3], { get: (t, k, r) => Reflect.get(t, k, r) }); for (let i = 0; i < 40; i++) { sum += len(list) + at(list, i % 3); putAt(list, i % 4, i); }
console.log(sum, len(list), String(list), log.length);
const out = [], S = Symbol("s"), fixed = Object.freeze({ prop: 1, value: 2, length: 3 }), bare = new Proxy(new Node(4), {}), acc = {}; Object.defineProperty(acc, "prop", { set(x) {}, configurable: false }); Object.defineProperty(acc, "value", { get() { return 1; }, configurable: false });
const lies = new Proxy(fixed, { get: () => 9, set: () => true }), honest = new Proxy(fixed, { get: (t, k) => t[k] }), refuses = new Proxy(new Node(1), { set: () => false }), noGet = new Proxy(acc, { get: () => 5, set: () => true });
const handler = { get get() { out.push("asked"); return (t, k) => String(k); } }, viaGetter = new Proxy({}, handler), inherits = new Proxy({}, Object.create({ get: (t, k) => "up " + String(k) })), odd = new Proxy({}, { get: 5 }), none = new Proxy({ prop: "own" }, { get: undefined, set: null });
class Handler { get(t, k, r) { return this.name + String(k) + (r === cls); } name = "H"; } const cls = new Proxy(new Node(2), new Handler()); const revoked = Proxy.revocable(new Node(1), {}); revoked.revoke();
const nested = new Proxy(new Proxy(new Node(8), processor), { get: (t, k) => k === "value" ? 80 : t[k] }), throwing = new Proxy({}, { get() { throw new RangeError("get"); }, set() { throw new RangeError("set"); } }), child = Object.create(new Proxy({ prop: "deep" }, { get: (t, k, r) => (r === child) + ":" + String(t[k]) }));
const arr = new Proxy(Object.freeze([1, 2]), { get: (t, k) => k === "length" ? 7 : 5 }), wrong = new Proxy(new Node(3), { get: (t, k) => k === "value" ? "text" : k === "prop" ? null : undefined });
const all = { bare, lies, honest, refuses, noGet, viaGetter, inherits, odd, none, cls, revoked: revoked.proxy, nested, throwing, child, arr, wrong };
for (const n in all) { const d = all[n]; for (let r = 0; r < (late ? 3 : 1); r++) out.push(n, tell(() => read(d)), tell(() => value(d)), tell(() => at(d, "prop")), tell(() => at(d, S)), tell(() => at(d, 0)), tell(() => len(d)), tell(() => put(d, 5)), tell(() => putAt(d, "prop", 6)), tell(() => putAt(d, 1, 7))); }
let deep = {}; for (let i = 0; i < 50; i++) { const t = deep; deep = new Proxy(t, { get: (q, k) => k === "value" ? (q.value ?? 0) + 1 : q[k] }); } out.push(value(deep));
const self = new Proxy({}, { get: (t, k, r) => r.value }); out.push(tell(() => value(self)).slice(0, 10));
console.log(out.join("\n"));
