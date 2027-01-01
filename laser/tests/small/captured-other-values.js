// A function that captures a value was compiled for one of them, and is called with others afterwards.
const f = p => [7, 1000, 3].map(x => x > p);
console.log(f(2000)); console.log(f(1)); console.log(f(10));
const c = p => class { constructor(a) { this.v = a + p; } up(x) { return x + p; } static s() { return p; } get g() { return p * 2; } };
console.log(new (c(1))(5), new (c(2))(5).up(1), c(3).s(), new (c(4))(1).g, new (c(5))(5).v);
const o = p => ({ get() { return p; }, set: x => p + x, n: function () { return typeof p; } });
console.log(o(1).get(), o("a").set(2), o("b").n(), o(3).get(), o(4).set(1), o(null).n());
const s = p => { const up = { a() { return "o" + p; } }; return { __proto__: up, a() { return super.a() + p; } }; };
console.log(s(1).a(), s(2).a(), s("x").a(), s(1).a());
const g = (p, q) => { const a = () => p, h = () => a() + q; return h; };
console.log(g(1, 2)(), g(5, 2)(), [g(1, 2), g(1, 7), g(3, 2)].map(x => x()), g("s", 2)(), g(1, 2)());
function* gen(p) { const t = () => p; yield t; }
console.log([...gen(1)].map(x => x()), [...gen(2)].map(x => x()));
const cmp = d => (a, b) => (a - b) * d;
console.log([3, 1, 2].sort(cmp(1)), [3, 1, 2].sort(cmp(-1)));
const memo = p => { let n = 0; return () => ++n + p; };
const m = memo(10);
console.log(memo(1)(), m(), m());
