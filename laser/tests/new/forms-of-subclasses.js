// Objects of many classes that extend the same one, several levels deep, made by turns: each has a form of its own.
const out = [];
class Base { constructor(a) { this.a = a; this.kind = new.target.name; } get twice() { return this.a * 2; } who() { return "base"; } }
class One extends Base { constructor(a) { super(a); this.one = 1; } who() { return "one"; } }
class Two extends Base { constructor(a) { super(a); this.two = 2; this.more = [a]; } who() { return "two:" + super.who(); } }
class Deep extends Two { x = 5; #p = 6; constructor(a) { super(a + 1); this.deep = this.x; } get p() { return this.#p; } who() { return "deep:" + super.who(); } }
class Plain extends One {} class Fields extends Base { b = this.a + 1; c = () => this.b; static s = 3; }
class Odd extends Base { constructor(a) { return a % 2 ? { odd: a } : (super(a), undefined); } }
const more = Array.from({ length: 30 }, (_, i) => class extends Base { constructor(a) { super(a); this["p" + i] = i; this.last = a; } who() { return "m" + i; } });
const all = [Base, One, Two, Deep, Plain, Fields, Odd, ...more];
let sum = 0; const keep = [];
for (let i = 0; i < 4000; i++) { const C = all[i % all.length], o = new C(i); sum += (o.a ?? 0) + (o.twice ?? 0) + (o.last ?? 0) + (o.who ? o.who().length : 0) + (o.p ?? 0); if (i % 397 === 0) keep.push(o); }
out.push(sum, keep.map((o) => JSON.stringify(o) + (o.who ? o.who() : "") + (o instanceof Two) + Object.keys(o).length).join("\n"));
// The prototype of a class that changes, `new.target` from Reflect.construct, a function as the parent, one that gets properties later, and many of them.
function Old(a) { this.a = a; } Old.prototype.who = function () { return "old" + this.a; }; class New extends Old { constructor(a) { super(a); this.n = 1; } }
function Late() { this.q = 1; } Late.prototype = Object.create(Base.prototype); const l = [];
for (let i = 0; i < 300; i++) {
  const o = i % 3 === 0 ? new New(i) : i % 3 === 1 ? Reflect.construct(Old, [i], Late) : Reflect.construct(New, [i], One);
  if (i === 150) { New.prototype.who = () => "changed"; Late.prototype = { who() { return "late"; } }; }
  for (let k = 0; k < i % 80; k++) o["k" + k] = k; if (i % 41 < 3) l.push(o.who() + Object.keys(o).length + (o instanceof New) + (Object.getPrototypeOf(o) === Late.prototype)); delete o.a; sum += Object.keys(o).length;
}
out.push(l.join(), sum);
class M extends Map { constructor(e) { super(e); this.extra = 1; } } class E extends Error { constructor(m) { super(m); this.code = 7; } } class L extends Array { sum() { return this.reduce((x, y) => x + y, 0); } }
for (let i = 0; i < 100; i++) { sum += new M([[i, 1]]).size + new M().extra + new E("x").code + L.from([1, 2, i]).sum(); } out.push(sum);
console.log(out.join("\n"));
