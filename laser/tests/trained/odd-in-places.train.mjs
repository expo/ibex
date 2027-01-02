var odd = false;

class P { constructor(i) { this.s = "t" + i; this.n = i % 3 ? i : undefined; this.o = { a: i, b: "b" + i }; this.u = i % 2 ? { a: i, b: "c" } : null; this.l = [i, i + 1]; this.f = i % 2 ? twice : thrice; this.m = new Map([[i, i]]); this.t = new Uint8Array(4); } }
function twice(x) { return x * 2; } function thrice(x) { return x * 3; }
const lit = i => ({ s: "t" + i, n: i % 3 ? i : undefined, o: { a: i, b: "b" + i }, u: i % 2 ? { a: i, b: "c" } : null, l: [i, i + 1], f: i % 2 ? twice : thrice, m: new Map([[i, i]]), t: new Uint8Array(4) });
const tryit = f => { try { const x = f(); return typeof x === "symbol" ? "symbol" : typeof x === "object" && x !== null ? "object " + Object.keys(x).length : typeof x === "function" ? "function" : typeof x + " " + String(x).replace(/(function|class|a =>)[^!]*/, "source"); } catch (e) { return e.name; } };
// Each of these reads the place in a way of its own.
const looks = {
  s: [p => p.s.length, p => p.s === "t5", p => typeof p.s, p => p.s ? 1 : 2, p => p.s + "!", p => `${p.s}`, p => p.s.charCodeAt(0), p => p.s == null, p => { const { s = "none" } = p; return s; }, p => p.s?.length, p => p.s ?? "nothing", p => p.s < "u", p => { switch (p.s) { case "t5": return 1; case 5: return 2; case null: return 3; default: return 4; } }],
  n: [p => p.n + 1, p => p.n === undefined, p => p.n | 0, p => typeof p.n, p => p.n ? 1 : 2, p => p.n === 5, p => { const { n = 7 } = p; return n; }, p => -p.n, p => p.n > 3, p => p.n ?? "nothing", p => Math.max(p.n, 1), p => p.l[p.n]],
  o: [p => p.o.a, p => p.o.b.length, p => p.o === p.o, p => typeof p.o, p => p.o ? 1 : 2, p => Object.keys(p.o).length, p => p.o == null, p => { const { a, ...r } = p.o; return a + Object.keys(r).length; }, p => ({ ...p.o, z: 1 }), p => "a" in p.o, p => p.o instanceof Object, p => Array.isArray(p.o), p => JSON.stringify(p.o), p => { p.o.a = 9; return p.o.a; }],
  u: [p => p.u.a, p => p.u?.a, p => p.u === null, p => p.u ? p.u.b : "no", p => typeof p.u, p => !p.u, p => (p.u || p.o).a],
  l: [p => p.l[0], p => p.l.length, p => { let s = 0; for (const x of p.l) s += x; return s; }, p => { let s = 0; for (let i = 0; i < p.l.length; i++) s += p.l[i]; return s; }, p => p.l.map(x => x + 1).join(), p => Array.isArray(p.l), p => [...p.l].length, p => { const [a, b] = p.l; return a + b; }, p => p.l.push(1), p => p.l.indexOf(1)],
  f: [p => p.f(2), p => typeof p.f, p => { const { f } = p; return f(3); }, p => p.f === twice, p => p.f ? 1 : 2, p => p.f.length, p => [1, 2].map(p.f).join()],
  m: [p => p.m.size, p => p.m.get(1), p => p.m.has(1), p => { let s = 0; for (const [k, v] of p.m) s += k + v; return s; }, p => p.m instanceof Map, p => [...p.m.keys()].length, p => p.m.set(1, 2).size],
  t: [p => p.t[0], p => p.t.length, p => { p.t[1] = 300; return p.t[1]; }, p => { let s = 0; for (let i = 0; i < p.t.length; i++) s += p.t[i]; return s; }, p => p.t instanceof Uint8Array, p => p.t.subarray(1).length],
};
const all = [p => JSON.stringify(p, (k, v) => typeof v === "bigint" ? "big" : v), p => Object.keys(p).join(), p => Object.values(p).map(x => typeof x).join(), p => Object.entries(p).length, p => Object.keys({ ...p, k: 1 }).join(), p => { const { s, ...r } = p; return Object.values(r).map(x => typeof x).join() + typeof s; }, p => typeof Object.assign({}, p).s, p => { let t = ""; for (const k in p) t += k + typeof p[k]; return t; }, p => typeof structuredClone({ s: p.s }).s];
const put = { s: (p, x) => { p.s = x; }, n: (p, x) => { p.n = x; }, o: (p, x) => { p.o = x; }, u: (p, x) => { p.u = x; }, l: (p, x) => { p.l = x; }, f: (p, x) => { p.f = x; }, m: (p, x) => { p.m = x; }, t: (p, x) => { p.t = x; } };
let sum = 0;
for (let i = 0; i < 400; i++) for (const p of [new P(i), lit(i)]) { for (const k in looks) { put[k](p, new P(i)[k]); for (const f of looks[k]) sum += tryit(() => f(p)).length; } for (const f of all) sum += tryit(() => f(p)).length; }
console.log(sum);
if (odd) {
  const strange = [undefined, null, true, false, 0, -0, 3, 2.5, NaN, 1e300, "", "text", "t5", 10n, 0n, Symbol("q"), {}, { a: "x" }, { b: 1, a: 2 }, [], [1, "two"], [, 1], a => a, class A { static a = 1; }, new Map([["k", "v"]]), new Set([1]), new Date(0), new Uint8Array(2), new Float64Array([1.5]), new DataView(new ArrayBuffer(4)), new Error("e"), Object.create(null), new Proxy({ a: 1 }, {}), new P(1), Math.max, Promise.resolve(1), function* () { yield 1; }(), Object.freeze({ a: 1, b: "f" })];
  for (const [i, x] of strange.entries()) for (const k in looks) for (const p of [new P(5), lit(5)]) { put[k](p, x); console.log(i, k, looks[k].map(f => tryit(() => f(p))).join("|"), all.map(f => tryit(() => f(p))).join("|")); }
}
let more = 0; for (let i = 0; i < 100; i++) for (const p of [new P(i), lit(i)]) for (const k in looks) for (const f of looks[k]) more += tryit(() => f(p)).length;
console.log(more);
