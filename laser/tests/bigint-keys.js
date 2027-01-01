// Equal BigInts need not live at the same address. Exercise small and
// grown tables, deletion, reinsertion and an iterator across replacement.
function trial(size) {
  const m = new Map(), set = new Set();
  const k = BigInt("98765432101234567890987654321");
  const other = k - BigInt(size) + BigInt(size);
  for (let i = 0; i < size; i++) {
    m.set(i, i);
    set.add(i);
  }
  m.set(k, "before");
  set.add(k);
  const it = m.values();
  for (let i = 0; i < size; i++) it.next();
  console.log(k === other, m.has(other), m.get(other), set.has(other));
  m.set(other, "after");
  set.add(other);
  console.log(m.size, set.size, it.next().value, it.next().done, m.get(k));
  console.log(m.delete(k + 0n), set.delete(BigInt(String(k))), m.has(k));
  const neg = 0n - k;
  m.set(neg, "negative");
  m.set(0n, "big");
  m.set(-0, "small");
  console.log(m.get(-BigInt(String(k))), m.get(BigInt("0")), m.get(0), m.has(other));
}
for (const n of [0, 6, 8, 20, 130]) trial(n);

const values = [];
for (let n = 1; n <= 120; ++n) {
  const x = (BigInt(n) << BigInt(n % 77)) + BigInt(n);
  values.push(x, -x);
}
const dict = new Map();
const set = new Set();
for (const k of values) {
  dict.set(k, String(k));
  set.add(k);
}
for (const k of values) {
  const twin = BigInt(String(k));
  if (dict.get(twin) !== String(k) || !set.has(twin)) throw new Error("lookup");
  if (!dict.delete(twin) || !set.delete(twin)) throw new Error("delete");
  dict.set(twin, 2);
  set.add(twin);
  if (dict.get(k) !== 2 || !set.has(k)) throw new Error("reinsertion");
}
console.log(dict.size, set.size);
const all = new Set([1, 1n, BigInt("1"), "1", false, null, undefined, NaN, NaN, -0, +0]);
console.log(all.size, all.has(BigInt("1")), all.has(1), all.has(NaN), all.has(0));
