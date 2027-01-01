// A property holds a function that is built in, and another one from some time on, which the training run never sees.
// The answers have to be right, and it must not cost a hand-over for each call: see out/durand-research-20261226-builtins.
function install(o) { o.op = Math.max }
function calc(o, i) { return o.op(i, 2) }
function takesMin(o) { return o.op === Math.min ? 1 : 0 }
function other(o, on) { if (on) { o.f = String; o.g = parseInt } return o }
function use(o, x) { return o.f(x) + o.g("12px") }
function run(t) {
  const r = { op: Math.min }; let sum = 0, min = 0;
  for (let i = 0; i < 20000; i++) { if (i === t) install(r); sum += calc(r, i); min += takesMin(r) }
  let s = 0; const q = other({ f: Number, g: Math.abs }, t < 5); for (let i = 0; i < 3000; i++) { const v = use(q, t < 5 ? "a" + i : i); s += typeof v === "string" ? v.length : v !== v ? 1 : 2 }
  console.log(sum, min, s);
}
run(1e9);
