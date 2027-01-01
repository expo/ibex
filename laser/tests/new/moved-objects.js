// Reads from objects that have become ordinary ones, through getters of modules, by names and by symbols.
const defProp = Object.defineProperty;
function accessProp(key) { return this[key]; }
function toModule(mod) { const to = {}; for (const key of Object.getOwnPropertyNames(mod)) defProp(to, key, { get: accessProp.bind(mod, key), enumerable: true }); return to; }
const exportsOf = (all) => { const to = {}; for (const name in all) defProp(to, name, { get: all[name], set: (x) => (all[name] = () => x), enumerable: true, configurable: true }); return to; };
let count = 0; function bump() { return ++count; }
const raw = { a: 1, default: (x) => x + 1, name: "raw" }; raw["late" + 1] = "late"; delete raw.a; raw.a = 2;
const first = toModule(raw), second = toModule(first), third = exportsOf({ bump: () => bump, count: () => count, default: () => raw });
const deep = toModule(third);
function use(i) { return [first.default(i), second.default(i), first.name, second.a, deep.count, deep.default.a, third.count].join(); }
let t = 0; const add = (s) => { for (let i = 0; i < s.length; i++) t = (t * 31 + s.charCodeAt(i)) | 0; };
for (let i = 0; i < 300; i++) { if (i % 50 === 0) { raw.name = "raw" + i; raw.a = i; deep.bump(); } if (i === 120) raw.default = (x) => x * 2; if (i === 200) { delete raw.a; raw.b = 1; raw.a = "again"; } add(use(i)); }
console.log(t, use(1), Object.keys(second).join());
// Frozen data that has moved.
const S = Symbol("s"), other = Symbol("other");
function entity(k) { return { id: k, kind: k % 2 ? "sale" : "refund", cents: k * 10, day: k % 7, [S]: k }; }
const list = Array.from({ length: 50 }, (_, k) => { const e = entity(k); if (k % 3 === 0) { e["x" + k] = 1; Object.freeze(e); } else if (k % 3 === 1) Object.freeze(e); return e; });
const names = ["id", "kind", "cents", "day", "nothing", "toString"];
function sumOf(e) { return e.id + e.cents + e.day + e.kind.length + (e[S] | 0) + (e[other] === undefined ? 1 : 0); }
function byName(e, i) { return typeof e[names[i % 6]]; }
let s = 0, u = ""; for (let r = 0; r < 40; r++) for (let k = 0; k < 50; k++) { s += sumOf(list[k]); if (r === 0) u += byName(list[k], k); }
console.log(s, u.length);
for (const e of list.slice(0, 4)) { try { "use strict"; e.id = 99; } catch (x) { console.log(x.name); } console.log(e.id); }
// Constants of a class, and things put on functions.
class Ev { constructor(p) { this.phase = p; } }
defProp(Ev, "NONE", { enumerable: true, value: 0 }); defProp(Ev, "AT", { enumerable: true, value: 2 }); defProp(Ev.prototype, "AT", { enumerable: true, value: 2 });
const f = function () {}; f.mark = 5; const g = () => 1; g.mark = 6; g.more = 1;
let c = 0; for (let i = 0; i < 200; i++) { const e = new Ev(i % 3); c += e.phase === Ev.NONE ? 1 : e.phase === Ev.AT ? 10 : e.AT; const q = i & 1 ? f : g; c += q.mark + (q.more ?? 0); if (i === 100) f.mark = 7; if (i === 150) { delete f.mark; f.other = 1; f.mark = 8; } }
console.log(c);
// Rest and spread of objects that nobody knows, and names that are missing.
const parsed = JSON.parse('[{"ref":1,"a":2,"b":{"c":3}},{"ref":null,"x":[1],"y":"z"},{"1":"one","ref":2,"0":"zero"}]');
function take({ ref, ...rest }) { return { ref, rest, all: { ...rest, extra: ref } }; }
for (let i = 0; i < 60; i++) { const r = take(parsed[i % 3]); if (i < 3) console.log(JSON.stringify(r)); }
const withGetter = { ref: 1, get now() { return ++count; }, z: 1 }, before = count; console.log(take(withGetter).rest.now - before, take(Object.freeze({ ref: 4, [S]: "sym" })).rest[S]);
const at = (l, i) => l[i]; const odd = [1, 2]; odd["undefined"] = "u"; odd["null"] = "n"; let w = "";
for (let i = 0; i < 20; i++) w += at([5, 6], i % 3 === 0 ? undefined : i % 2) + at(odd, i % 2 ? undefined : null) + at({ undefined: 7 }, undefined);
console.log(w);
// `this` in a getter of an object that has moved is still that object.
const home = { get me() { return this; }, plain: 1 }; home["more" + 1] = 1; delete home.plain; home.late = 2;
const over = toModule(home), top2 = toModule(over); let same = 0;
for (let i = 0; i < 100; i++) { if (over.me === home) same++; if (top2.me === home) same += 1000; if (accessProp.bind(home, "me")() === home) same += 100000; }
console.log(same);
