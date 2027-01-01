// Keep the calls simple enough for compiled JSON, including its literal keys.
// Compare every code unit, including the ones next to a buffer boundary.
let sum = 0;
function add(s) {
  for (let i = 0; i < s.length; i++) sum = (Math.imul(33, sum) ^ s.charCodeAt(i)) >>> 0;
}
const pieces = ["", "é", "ÿ", "\u0000", "\u001f", '"', "\\", "\b\t\n\f\r", "\u07ff", "\u0800",
                "中", "\ud800", "\udfff", "\ud800\udc00", "\udbff\udfff", "🚀", "abcdefgh"];
const strings = [];
for (let i = 0; i < 96; i++) {
  const left = "a".repeat(i), right = "Z".repeat(96 - i);
  for (const part of pieces) strings.push(left + part + right);
}
strings.push("\0".repeat(40000), "\ud800".repeat(90000), "🚀é\n".repeat(30000));
const doc = JSON.stringify(strings);
add(doc);
const copy = JSON.parse(doc);
let wrong = 0;
for (let i = 0; i < strings.length; i++) if (strings[i] !== copy[i]) wrong++;
console.log(doc.length, sum, wrong);
const rows = [];
for (let i = 0; i < 80; i++) {
  rows.push({id: i, "π": "x" + i, "a\tb": "\0", cost: i / 100, age: i * 10000000000,
             active: true, small: i - 80, quote: '"', ok: null, title: "abc", end: i});
}
const records = JSON.stringify(rows);
add(records);
const again = JSON.parse(records);
add(JSON.stringify(again));
console.log(again[2]["π"], again[7].end, again[40]["a\tb"].length, sum);
const numbers = [-0, 0, -1, 9, 10, 99, 100, -10000, 1e15, 1e16, 1e20, 1e21, 1e-6,
                 1e-7, 5e-324, Number.MAX_VALUE, 9007199254740991, 9007199254740992,
                 NaN, Infinity, -Infinity];
const text = JSON.stringify(numbers);
console.log(text, JSON.stringify(JSON.parse(text)));
for (const n of [498, 499, 500, 501, 550]) {
  const tree = JSON.parse("[".repeat(n) + "123" + "]".repeat(n));
  const out = JSON.stringify(tree);
  add(out);
  console.log(n, out.length, sum);
}
// Exercise each lane of an eight-digit read. Some replacements are still JSON.
for (let pos = 0; pos < 9; pos++) {
  let good = 0;
  const digits = "876543219";
  for (const c of ["0", "9", "-", " ", "e", ".", "/", ":", "\x00", "ÿ", "雪"]) {
    const s = digits.slice(0, pos) + c + digits.slice(pos + 1);
    try { add(JSON.stringify(JSON.parse("[" + s + "]"))); good++; }
    catch (e) { add(e.name); }
  }
  console.log(pos, good, sum);
}
