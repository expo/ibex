// What goes over the properties of an object calls its getters, which can change what is read before and after.
let calls = 0; const p = { get x() { calls++; return 7; } };
function values() { return [calls, Object.values(p), calls]; } function entries() { return [calls, Object.entries(p), calls]; }
function keys() { return [calls, Object.keys(p), calls]; } function spread() { const a = calls, o = { ...p }; return [a, o, calls]; }
function assign() { const a = calls, o = Object.assign({}, p); return [a, o, calls]; } function json() { const a = calls, s = JSON.stringify(p); return [a, s, calls]; }
function rest() { const a = calls, { y, ...o } = p; return [a, y, o, calls]; }
for (let i = 0; i < 3; i++) console.log(JSON.stringify([values(), entries(), keys(), spread(), assign(), json(), rest()]));
const box = { n: 1 }, q = { get a() { box.n++; return box.n; }, b: 2 };
function field() { const a = box.n, l = Object.values(q), b = box.n; return a + ":" + l + ":" + b; } for (let i = 0; i < 4; i++) console.log(field());
const list = [1, 2, 3], r = { get cut() { list.length = 1; return list.length; } };
function shorter() { const n = list.length; Object.entries(r); return [n, list.length, list[1]]; } console.log(JSON.stringify(shorter()), JSON.stringify(shorter()));
class C { #v = 0; get v() { return ++this.#v; } } Object.defineProperty(C.prototype, "v", { enumerable: true }); const c = new C();
function own() { const l = []; for (const k in c) l.push(k, c[k]); return l.concat(Object.values(c)); } console.log(own().join(), own().join());
