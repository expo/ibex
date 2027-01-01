// Long division of big integers: borrows that go through all words, a guess for a digit that is one too large and is taken back, and every length around the borders of a word
const limbs = (...xs) => xs.reduceRight((a, x) => (a << 32n) | BigInt(x), 0n);
const cases = [
  [limbs(3, 0, 0x80000000), limbs(1, 0, 0x20000000)], [limbs(0, 0, 0x80000000, 0x7fffffff), limbs(1, 0, 0x80000000)], [limbs(0, 0xfffffffe, 0x80000000), limbs(0xffff, 0x80000000)],
  [limbs(0, 0xfffffffe, 0, 0x80000000), limbs(0xffffffff, 0, 0x80000000)], [limbs(0, 0, 0, 0x80000000, 0x7fffffff), limbs(1, 0, 0, 0x80000000)],
  [(1n << 128n) - 1n, (1n << 64n) - 1n], [1n << 128n, (1n << 64n) + 1n], [(1n << 192n) - 1n, (1n << 65n) - 1n], [1n << 4096n, (1n << 2048n) - 1n], [(1n << 4096n) - 1n, (1n << 2047n) + 1n],
];
let seed = 88172645463325252n;
const mask = (1n << 64n) - 1n;
const next = () => { seed ^= (seed << 13n) & mask; seed ^= seed >> 7n; seed ^= (seed << 17n) & mask; return seed; };
const wide = (bits) => { let x = 0n; for (let i = 0; i < bits; i += 64) x = (x << 64n) | next(); return (x & ((1n << BigInt(bits)) - 1n)) | (1n << BigInt(bits - 1)); };
for (let a = 1; a < 400; a += 13) for (let b = 1; b <= a; b += 17) cases.push([wide(a), wide(b)]);
// Words that are all ones or all zeros are where a guess is wrong most often.
const odd = [0n, 1n, 0xffffffffn, 0x80000000n, 0x7fffffffn, 0xfffffffen];
for (let i = 0; i < 1500; i++) {
  let u = 0n, v = 0n;
  for (let k = 0; k < 6; k++) u = (u << 32n) | odd[Number(next() % 6n)];
  for (let k = 0; k < 2 + i % 3; k++) v = (v << 32n) | odd[Number(next() % 6n)];
  if (v !== 0n) cases.push([u, v]);
}
let wrong = 0, sum = 0n;
for (const [u, v] of cases) for (const [x, y] of [[u, v], [-u, v], [u, -v], [-u, -v]]) {
  const q = x / y, r = x % y, a = r < 0n ? -r : r;
  if (q * y + r !== x || a >= (y < 0n ? -y : y) || (r !== 0n && (r < 0n) !== (x < 0n))) { if (wrong++ < 5) console.log("wrong:", x, y, q, r); }
  sum = (sum * 31n + (q ^ r)) & mask;
}
console.log(cases.length, "divisions four times,", wrong, "wrong,", sum);
for (const [u, v] of cases.slice(0, 10)) console.log((u / v).toString(16), (u % v).toString(16));
console.log((12345678901234567890123456789n ** 9n).toString().length, String(7n ** 500n).slice(-20), BigInt("9".repeat(300)) / BigInt("9".repeat(150)) % 1000007n);
try { 1n / 0n; } catch (e) { console.log(e.name, e.message); }
