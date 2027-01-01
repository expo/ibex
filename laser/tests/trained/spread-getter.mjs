// An array becomes one with a getter only after training: seen from the call that spreads it, it is still the array that it was.
let visits = 0, calls = 0, score = 0;
function f(x, y, z) { calls++; return x * 100 + y * 10 + (z === undefined ? 9 : z); }
function go(a) { return f(...a); }
function many(a) { return Math.max(...a) + String.fromCharCode(...a).length; }
function run(last) {
  const a = [1, 2, 3], b = [1.5, 2.5, 3.5], c = ["1", "2", "3"];
  for (let i = 0; i < 1200; i++) {
    if (i === last) for (const l of [a, b, c]) Object.defineProperty(l, 0, { get() { visits++; l.length = 2; return 5; } });
    score += go(a) + go(b) + go(c) + many(a);
  }
  console.log(score, calls, visits, a.length, b.length, c.length);
}
run(1180);
