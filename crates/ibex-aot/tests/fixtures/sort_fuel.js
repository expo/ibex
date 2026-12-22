let count = 0;
function compare(a, b) { ++count; return a - b; }
function fail(a, b) { if (++count === 3) throw "stop"; return b - a; }
function pure(a, b) { return a - b; }
const answers = [];
for (const size of [1023, 1024, 1025, 2048, 3072, 4096]) {
  const a = [];
  for (let i = size; i > 0; --i) a.push(i);
  a.sort(compare);
  count = 0;
  try { a.sort(fail); } catch (e) { answers.push(e + count + ":" + a[0]); }
  a.sort(pure);
  answers.push(a[size-1]);
}
console.log(answers.join(","));
