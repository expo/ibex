// JSON.stringify while toJSON, getters or a function change what is being written.
const show = (f) => { try { console.log(f()) } catch (e) { console.log(e.name) } };
class P { constructor(a, b) { this.a = a; this.b = b; this.c = 3 } }
const dict = (...l) => { const o = {}; for (let i = 0; i < l.length; i += 2) o[l[i]] = l[i + 1]; return o };
for (let round = 0; round < 3; round++) {
  let o; const cut = { toJSON() { delete o.c; o.d = "new"; return "cut" } }, change = { toJSON() { o.c = [1, { x: round }]; return null } }, none = { toJSON() { return undefined } };
  show(() => JSON.stringify(o = { a: 1, b: cut, c: 3 })); show(() => JSON.stringify(o = new P(1, cut))); show(() => JSON.stringify(o = new P(cut, 2))); show(() => JSON.stringify(o = dict("a", 1, "b", cut, "c", 3, "z" + round, 4)));
  show(() => JSON.stringify(o = { a: change, c: 3 })); show(() => JSON.stringify(o = new P(change, change))); show(() => JSON.stringify(o = dict("k", change, "c", 3)));
  show(() => JSON.stringify([o = new P(1, cut), o, dict("q", o, "r", none, "s", new P(none, 2))])); show(() => JSON.stringify({ x: { y: { z: o = new P(cut, 1) }, after: o }, last: [o, 1] }));
  show(() => JSON.stringify(o = { a: 1, get b() { delete o.c; return 2 }, c: 3, e: 4 })); show(() => JSON.stringify({ in: o = { a: 1, get b() { o.e = 5; return 2 }, c: 3, e: 4 }, p: new P(1, 2) }));
  const l = [1, new P(1, 2), { toJSON() { l.length = 4; l.push("late"); return "short" } }, 4, 5]; show(() => JSON.stringify(l)); show(() => JSON.stringify({ l: [dict("x", 1)], m: new Map([[1, 2]]), n: new P(new Date(0), new Set) }));
  show(() => JSON.stringify(o = new P(1, dict("u", 2)), (k, v) => { if (k === "a") delete o.c; return v })); show(() => JSON.stringify(dict("b", 1, "7", 2, "a", 3, "0", 4))); show(() => JSON.stringify({ b: 1, 7: 2, a: new P(undefined, () => 1), 0: 4 }));
  show(() => JSON.stringify(new P(new P(1, 2), new Proxy({ a: 1, b: o }, {})), null, 1)); show(() => JSON.stringify(new P(new Proxy([1, 2], { get(t, k) { if (k === "1") o.extra = 1; return t[k] } }), o))); show(() => JSON.stringify(dict("n", new Number(3), "s", Object("t"), "b", Object(false), "u", undefined, "f", show)));
  show(() => { const r = new P(1, 2); r.b = dict("up", r); return JSON.stringify(r) }); show(() => JSON.stringify(new P(1n, 2))); show(() => { BigInt.prototype.toJSON = function () { return "big" + this }; try { return JSON.stringify(new P(1n, 2)) } finally { delete BigInt.prototype.toJSON } });
  show(() => { P.prototype.toJSON = function () { return this.a }; try { return JSON.stringify([new P(1, 2), dict("v", new P([2], 3))]) } finally { delete P.prototype.toJSON } }); show(() => { Object.prototype.toJSON = () => "all"; try { return JSON.stringify([dict("w", 1), new P(1, 2)]) } finally { delete Object.prototype.toJSON } }); show(() => JSON.stringify([dict("w", 1), new P(1, 2)]));
}
