// Functions all look alike to the interpreter, but each has its own prototype and its own name, length and prototype.
class A { static s = "from A" } class B extends A {} class K {}
async function as() {} function* gen() {} function f() {} const ar = x => x;
const list = [K, B, f, as, gen, ar, A, Math.max], rev = list.slice().reverse(), extra = l => { for (const g of l) g.extra = 1 };
const s = o => o.s, c = o => o.constructor.name, n = o => o.name, l = o => o.length, p = o => typeof o.prototype, z = o => o.zz, e = o => o.extra;
const all = q => [s, c, n, l, p, z, e].map(r => q.map(g => String(r(g))).join()).join(" | ");
for (let i = 0; i < 40; i++) all(i & 1 ? list : rev); console.log(all(list)); extra([f, B, Math.max]); for (let i = 0; i < 40; i++) all(rev); console.log(all(list));
Object.setPrototypeOf(f, { s: "set", zz: "set", constructor: K }); console.log(all(list)); A.zz = "late"; console.log(all(rev)); B.zz = "own"; console.log(all(list));
Object.defineProperty(ar, "name", { value: "renamed" }); Object.defineProperty(as, "zz", { get() { return "got" } }); console.log(all(list)); delete ar.name; delete A.zz; console.log(all(rev));
Function.prototype.zz = "all"; console.log(all(list)); delete Function.prototype.zz; console.log(all(list));
const px = new Proxy(A, { get(t, k, r) { return k === "zz" ? "trapped" : Reflect.get(t, k, r) } }); class P extends px {} console.log(all([P, B, K, P]), typeof P.prototype);
