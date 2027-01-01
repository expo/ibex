// A limit keeps the call to split even in compiled code. Retain earlier
// results while later calls allocate, then change the length and element kind.
const rows = [];
const words = ["", "Élan", "\ud800", "abc", "abc", "abc", "π", "z"];
let sum = 0;
for (let i = 0; i < 160; ++i) {
  let line = words.join(",") + i;
  let a = line.split(",", 1 + i % 12);
  sum += a.length + a[a.length - 1].length;
  rows.push(a);
}
for (let i = 0; i < rows.length; i++) {
  let a = rows[i];
  if (i % 3 === 0) a.length = 0;
  a.push({n:i}, i);
  sum += a.length + a[a.length - 2].n + a[a.length - 1];
}
console.log(rows.length, sum, JSON.stringify(rows[55]));
// An object can get a splitter of its own after the first call. (Node 24 also asks what a primitive inherits, ECMAScript doesn't since 2025.)
function parts(s, t, k) { return s.split(t, k); }
console.log(parts("a!b!c", "!", 2).join(","));
let calls = 0;
const bang = new String("!");
Object.defineProperty(String.prototype, Symbol.split, {
  configurable: true,
  get() {
    ++calls;
    let separator = String(this);
    return function (s, k) {
      delete String.prototype[Symbol.split];
      return [s, k, separator, s.split(separator, k).join("_")];
    };
  }
});
console.log(JSON.stringify(parts("a!b!c", bang, 2)), calls);
console.log(JSON.stringify(parts("a!b!c", bang, 2)), calls);
