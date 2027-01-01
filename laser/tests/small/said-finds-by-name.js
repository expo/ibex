// One function stays in C and another one is written as Laser, and both find a property by a name that is not known before
class DictIter {
  constructor() { this.i = 0; }
  [Symbol.iterator]() { return this; }
  next() {
    const r = {};
    r["k" + this.i] = 1;
    r.value = this.i++;
    r.done = this.i > 1;
    return r;
  }
}
function inLaser(rec, k) {
  return rec[k];
}
function inC(it, rec, k) {
  let s = 0;
  for (const x of it) s += x;
  return s + rec[k] + inLaser(rec, k);
}
const keys = ["a", "b"];
for (let i = 0; i < keys.length; i++) {
  console.log(inC(new DictIter(), { a: 1, b: 2 }, keys[i]));
}
