// A product that was always exact in the training run, of something that can be missing here.
const M = 0;
const out = [];
const log = (...xs) => { out.push(xs.map(x => String(x)).join(" ")); return xs[0]; };
const tried = (n, f, ...xs) => { try { log(n, f(...xs)); } catch (e) { log(n, "threw", e.name); } };
function adder(a) { return x => x + a; }
function* gen(a, s) { yield a; yield s; }
function f0(p0, p1) { log(p0?.k?.n * (65536 * 100)); }
function f1(p0, p1) {
  for (let i = 0; i < [-3.75, 100.125, 2.25].length; i += 2) {
    const g = gen(1, "k1");
    log(g.next().value, g.next(adder(i)(Math.abs(i))).done, g.next().value, [...g].length);
    for (const c of `${"a".indexOf("xyz")}-${"one two"[i]}`) log(c);
  }
}
for (let r = 0; r < 12; r++) {
  tried("f0", f0, { n: 7, s: "a", k: { n: 255, s: "k1", k: null } }, "one two");
  tried("f0", f0, M && r % 3 === 2 ? {} : { n: 3, s: "a", k: { n: 1000, s: "one two", k: 1 } }, M && r % 4 === 3 ? true : "12");
  tried("f1", f1, new Float64Array([2.25]), -3.75);
}
console.log(out.join("\n"));
