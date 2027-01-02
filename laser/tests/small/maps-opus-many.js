// Heap 4095
// A large one beside many small ones that grow: what the large one needed must not be given to all of them, or memory runs out.
const large = new Set(Array(300000).keys());
const small = new Set(Array(2048).keys());
const all = [];
for (let i = 0; i < 700; i++) { const s = new Set(small); s.add(-1 - i); all.push(s); }
let sum = 0;
for (const s of all) sum += s.size;
console.log(large.size, sum, all.every((s, i) => s.has(-1 - i) && s.has(2047) && !s.has(2048)));
const maps = [];
const big = new Map(Array(300000).entries());
for (let i = 0; i < 300; i++) { const m = new Map(); for (let j = 0; j < 40; j++) m.set(j * 3, i); maps.push(m); if (i % 100 == 0) big.set("n" + i, i); }
sum = 0;
for (const m of maps) sum += m.size + m.get(39);
console.log(big.size, sum);
