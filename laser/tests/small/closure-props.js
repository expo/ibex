// Functions that hold values and get properties, or are asked for their prototype.
function parts(k) {
  let n = 0;
  function A(x) { n++; return k + x + n }
  const B = x => k * x; function Self(x) { return x ? Self : n }
  const Named = function me(x) { return x > 0 ? me(x - 1) + k : me === Named };
  class C { get() { return k + n } }
  return { A, B, Self, Named, C, bump: () => ++n };
}
const p = parts(3), q = parts(10); let s = 0;
for (let i = 0; i < 300; i++) { s += p.A(i) + q.B(i); if (i === 100) { p.A.label = "a"; q.B.note = { t: 1 } } if (i === 200) s += p.A.prototype.constructor === p.A ? 1 : 1000 }
console.log(s, p.A.label, q.B.note.t, p.bump(), q.bump(), p.A(0), Object.keys(p.A), q.B.prototype, p.A.length, p.A.name);
p.Self.x = 1; console.log(p.Self(1) === p.Self, p.Self(0), p.Self(1).x); p.Named.y = 2; console.log(p.Named(4), p.Named(0));
const made = []; for (let i = 0; i < 2000; i++) { const f = v => v + i; if (i % 3 === 0) f.id = i; made.push(f) }
let t = 0; for (const f of made) t += f(1) + (f.id || 0); console.log(t);
function Old(a) { this.a = a } const Make = (z => { function T(a) { this.a = a + z } T.prototype.sum = function (b) { return this.a + b + z }; return T })(5);
let u = 0; for (let i = 0; i < 200; i++) u += new Make(i).sum(1); console.log(u, new Make(1) instanceof Make, new Make(2).constructor === Make, new Old(1).a);
const g = parts(1).A; g.call = null; Object.freeze(g); console.log(g(1), Object.isFrozen(g), g.apply(null, [2]));
