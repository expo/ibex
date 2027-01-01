// `call` and `apply` on functions that only the interpreter knows.
const made = [(function (a, b) { return [this.k, a, b].join(); }).bind({ k: "bound" }), (a, b) => "arrow" + a + b, Math.max, function (...x) { return this.n + x.length; }];
const pick = (i) => made[i % made.length], o = { n: 7 };
const log = [];
for (let i = 0; i < 12; i++) {
  const f = pick(i), l = i % 3 ? [i, 2] : JSON.parse("[1, 2, 3]");
  log.push(f.call(o, i, 1), f.apply(o, l), f.apply(o, arguments0(i, 4)));
  try { log.push((i % 5 ? f : i).apply(o, l)); } catch (e) { log.push(e.constructor.name); }
  try { log.push((i % 7 ? f : { apply: () => "own" }).apply(o, l)); } catch (e) { log.push(e.constructor.name); }
}
function arguments0() { return arguments; }
console.log(log.join(" "));
