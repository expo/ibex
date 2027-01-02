// Array.from and other built-ins whose callback goes on in the interpreter, and gives something that does not fit into the array.
const MASK = 0xffffffffffffffffn;
function make(state) { return function () { const s = BigInt(state & MASK); state = s * 5n + 1n; return s >> 3n; }; }
const rand = make(0xa187eb39cdcaed8f31c4b365b102e01en);
const KEYS = Array.from({ length: 2 }, () => Array.from({ length: 6 }, () => Array.from({ length: 128 }, () => rand())));
const EP = Array.from({ length: 8 }, () => rand()), NOTHING = 0n;
class Board {
  hash = 0n; at = -1;
  key(i) { return i % 7 === 3 ? 0n : KEYS[i & 1][i % 6][i]; }
  side() { return this.at === -1 ? NOTHING : EP[this.at & 7]; }
  move(i) { this.hash ^= this.key(i); this.hash ^= this.side(); this.at = i; this.hash ^= this.side(); }
}
let h = 0n, out = "";
for (let r = 0; r < 300; r++) { const b = new Board(); for (let i = 0; i < 128; i += 1 + (r % 3)) { b.move(i); h ^= KEYS[i & 1][i % 6][i] + BigInt(i + r); } if (r % 60 === 0) out += (b.hash ^ h).toString(16) + " "; }
console.log(out);
// The same with ordinary numbers in most places, and something else in the last ones.
const some = (n, odd) => Array.from({ length: n }, (_, i) => (i % 50 === 49 ? odd : i * 2));
let sum = 0; const texts = [];
for (let r = 0; r < 200; r++) { const l = some(60, r % 40 === 39 ? "text" : r % 9 === 8 ? 1.5 : 7); for (let i = 0; i < l.length; i++) { const x = l[i]; if (typeof x === "number") sum += x; else texts.push(x + i); } }
console.log(sum, texts.join());
const big = (x) => (x % 40 === 39 ? BigInt(x) : x), list = Array.from({ length: 80 }, (_, i) => i); let all = "";
for (let r = 0; r < 120; r++) {
  const m = list.map(big), f = list.flatMap((x) => (x % 30 === 29 ? [big(x + 10), r] : [x])), k = m.filter((x) => BigInt(x) % 3n === 0n); let n = 0;
  for (let i = 0; i < m.length; i++) n += typeof m[i] === "number" ? m[i] : 1000; for (let i = 0; i < f.length; i++) n += typeof f[i] === "bigint" ? 1 : f[i]; if (r % 30 === 0) all += n + ":" + k.length + ":" + String(k[13]) + " ";
}
console.log(all);
