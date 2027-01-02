// Minimal reproducer: both-bound-receiver-gc.js
function churn() { for (let i = 0; i < 60; i++) ({ a: i, b: "junk" + i }); }
function pad() { const a = []; for (let i = 0; i < 20; i++) a.push({ p: i, q: i + 1, r: i + 2, s: i + 3 }); return a.length; }
function setup(o) {
  const nameObj = { toString() { delete o.x; churn(); return "MyName"; } };
  pad();
  const msg = "MyMessage_" + "m".repeat(150);
  pad();
  const errLike = { name: nameObj, message: msg };
  pad();
  const g1 = Error.prototype.toString.bind(errLike);
  pad();
  const g2 = g1.bind(null);
  pad();
  Object.defineProperty(o, "x", { configurable: true, enumerable: true, get: g2 });
}
const o = {};
setup(o);
console.log(Object.values(o)[0]);
