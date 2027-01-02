// Getters and odd numbers on the prototype of a function that is used as a class, asked for in many ways.
function P(v) { this.v = v; }
Object.defineProperty(P.prototype, "get", { get() { return this.v * 2; }, set(x) { this.v = x; }, configurable: true });
Object.defineProperty(P.prototype, "only", { get() { return "only" + this.v; }, configurable: true });
P.prototype.none = NaN; P.prototype.minus = -0; P.prototype.big = Infinity; P.prototype.half = 0.5; P.prototype.zero = 0; P.prototype.text = "t"; P.prototype.no = null; P.prototype.m = function () { return this.get + 1; };
const out = [], say = (...x) => out.push(x.map((y) => Object.is(y, -0) ? "-0" : String(y)).join());
for (let i = 0; i < 30; i++) {
  const p = new P(i), { get, only, none, minus } = p; say(get, only, none, minus, 1 / p.minus, 1 / p.zero, p.big, p.half, p.zero, p.text, p.no, p.m());
  p.get = i + 5; say(p.v, p.get, "get" in p, "only" in p, Object.hasOwn(p, "get"), p.only?.length, `${p.only}`);
  try { p.only = 3; say("set", p.only); } catch (e) { say(e.name); }
  p.get++; p.get += 2; say(p.v); delete p.v; say(p.get, "v" in p); const q = { ...p, v: 1 }; say(Object.keys(q)); p.none = 1; say(p.none, new P(1).none);
  if (i === 20) { P.prototype.minus = 0; P.prototype.zero = -0; } if (i === 25) { P.prototype.none = 4; P.prototype.big = -Infinity; }
}
console.log(out.join("\n"));
