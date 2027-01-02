// Minimal reproducer: both-bound-apply-fn-gc.js
function churn() { for (let i = 0; i < 60; i++) ({ a: i, b: "junk" + i }); }
function pad() { const a = []; for (let i = 0; i < 20; i++) a.push({ p: i, q: i + 1, r: i + 2, s: i + 3 }); return a.length; }
function setup(o) {
  const secret = { tag: "SECRET_" + "s".repeat(150) };
  pad();
  const fn = function (a, b) { return secret.tag + ":" + a + ":" + b; };
  pad();
  const list = {
    get length() { delete o.x; churn(); return 2; },
    get 0() { churn(); return "A"; },
    get 1() { churn(); return "B"; }
  };
  pad();
  const g1 = Function.prototype.apply.bind(fn, null, list);
  pad();
  const g2 = g1.bind(null);
  pad();
  Object.defineProperty(o, "x", { configurable: true, enumerable: true, get: g2 });
}
const o = {};
setup(o);
console.log(Object.values(o)[0]);
