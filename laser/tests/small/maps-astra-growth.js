// Every tail length, two character widths and unequal text with the same
// prefix. Use flat keys, subviews and independently made equal keys.
function word(i) {
  return (i % 3 === 1 ? "長い接頭辞のある言葉" : "ab\x00defgh") +
    "x".repeat(i % 17) + "-" + i;
}
function piece(i) {
  const w = word(i), left = " ".repeat(1 + i % 7);
  return ("!" + left + w + "trailer!!").slice(1, -1).slice(left.length, -8);
}
const keys = [], values = [], n = 1050;
for (let i = 0; i < n; ++i) {
  keys.push(i % 2 ? word(i) : piece(i));
  values.push(i * 13 + 1);
}
const m = new Map(), s = new Set();
const d = {};
let errors = 0, sum = 0;
function check(ok) { if (!ok && ++errors < 6) console.log("error", errors); }
for (let i = 0; i < n; ++i) {
  const k = keys[i];
  m.set(k, values[i]); s.add(k); d[k] = values[i];
}
const cursor = m.keys(), setCursor = s.entries();
for (let i = 0; i < 432; ++i) { check(cursor.next().value === keys[i]); setCursor.next(); }
for (let i = 0; i < n; ++i) {
  const k = i % 2 ? piece(i) : word(i);
  check(m.get(k) === values[i] && s.has(k) && d[k] === values[i]);
  if (i % 4 !== 1) { check(m.delete(k) && s.delete(k)); delete d[k]; }
}
const copy = new Map(m), t = new Set(s);
for (let i = 0; i < n; ++i) {
  const k = piece(i);
  const stay = i % 4 === 1;
  check(copy.has(k) === stay && t.has(k) === stay && (k in d) === stay);
  m.set(k, -i); s.add(k); d[k] = -i;
}
const big = 987654321098765432109876543210987654321000n;
for (let i = 0; i < n; ++i) {
  const k = big + BigInt(i);
  m.set(k, i); s.add(k);
}
let count = 0;
for (const k of cursor) {
  const entry = setCursor.next().value;
  check(entry[0] === k && entry[1] === k);
  sum = (Math.imul(sum, 23) + m.get(k)) | 0;
  ++count;
}
check(setCursor.next().done);
for (let i = 0; i < n; ++i) {
  const k = BigInt(String(big + BigInt(i)));
  check(m.get(k) === i && s.has(k));
  check(m.get(word(i)) === -i && d[word(i)] === -i);
}
const a = m.values(), b = s.values();
a.next(); b.next(); m.clear(); s.clear();
for (let i = 0; i < 12; ++i) { m.set(i, i + 1); s.add(i); }
console.log("growth", errors, count, sum, m.size, s.size, [...a].join(), [...b].join());
