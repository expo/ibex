// A function that stays in C, with a loop that the interpreter hands back and with sort()
class DictIter {
  constructor() { this.i = 0; }
  [Symbol.iterator]() { return this; }
  next() {
    let d = {};
    for (let k = 0; k < 2; k++) d["k" + k] = k;
    d.value = this.i++;
    d.done = this.i > 2;
    return d;
  }
}

function f() {
  let s = 0;
  for (let v of new DictIter()) s += v;
  return s + [3, 1, 2].sort((a, b) => a - b)[0];
}

// Enable general copies via Promise/eval-style fallback
Promise.resolve(1).then(() => {});
console.log(f());
