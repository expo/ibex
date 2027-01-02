// What compiled code refuses to do, because it does not know enough or because nobody has written it: the interpreter does it.
class Point { constructor(x, y) { this.x = x; this.y = y; } toJSON(key) { return { px: this.x, key }; } get sum() { return this.x + this.y; } }
class Named { constructor(n) { this.n = n; } toString() { return "<" + this.n + ">"; } }
class Gone { toJSON() { return undefined; } }
function show(...l) { console.log(l.map((x) => String(x)).join(" ")); }

function json() {
  show(JSON.stringify([new Point(1, 2), { a: new Point(3, 4) }, new Gone(), { g: new Gone(), h: 1 }]));
  show(JSON.stringify(undefined), typeof JSON.stringify(undefined), JSON.stringify(null), JSON.stringify(show), JSON.stringify([undefined, show, 1]));
  const some = [1, undefined, show, "x", { f: show, u: undefined, z: null }];
  for (const x of some) show(JSON.stringify(x), typeof JSON.stringify(x));
  show(JSON.stringify({ a: some[0], b: some[1], c: some[2] }), JSON.stringify(new Gone()));
}
function names() {
  const o = { x: 1, y: undefined }, p = new Point(5, 6), a = [1, 2, 3];
  show("x" in o, "y" in o, "z" in o, "toString" in o, "x" in p, "sum" in p, "q" in p, 1 in a, 3 in a, "length" in a);
  let key = "x"; if (a.length > 5) key = "y";
  show(p[key], p["s" + "um"], a["len" + "gth"], o[key]);
  p["y" + ""] = 70; p[key] += 1;
  show(p.x, p.y, p.sum);
}
function compare() {
  const n = new Named("7"), l = [5], k = [n, l, "5", 5, null, undefined, "<7>", true];
  show(...k.map((x) => k.map((y) => (x == y ? 1 : 0)).join("")));
  show(l == 5, l == "5", n == "<7>", n != "<7>", n == null);
}
function kinds() {
  const l = [new Point(1, 2), new Named("a"), new Gone(), [1], { a: 1 }];
  for (const c of [Point, Named]) show(...l.map((x) => x instanceof c));
}
function builtins() {
  show(["1", "2", "3x", ""].map(Number).join(), [0, 1, "", "a", null].filter(Boolean).length, [1.5, -2.5].map(Math.abs).join(), ["a", "b"].map(String).join("-"));
  show(typeof Math.max, [3, 1, 2].map(String).sort().join());
}
function removed() {
  const a = { x: 1, y: 2 }, l = [a, new Point(1, 2)];
  for (const o of l) { delete o.y; show(o.x, o.y, "y" in o); }
  show(Object.keys(a).join(), JSON.stringify(a));
}
function typed() { const t = new Uint8Array([1, 2, 300]); show(t.length, t.join(), 1 in t, 5 in t); }
for (const f of [json, names, compare, kinds, builtins, removed, typed]) { f(); f(); }
