function* g(n) { for (let i = 0; i < n; i++) yield { i, s: "x".repeat(i) }; }
const l = [...g(50)]; console.log(l.length, l[49].s.length);
const it = { [Symbol.iterator]() { let k = 0; return { next() { return { done: k > 5, value: { k: k++ } }; }, return() { console.log("closed"); return {}; } }; } };
for (const x of it) { if (x.k == 3) break; }
console.log(Object.fromEntries([...Array(5)].map((_, i) => [`k${i}`, { i }])), Array.from(it, x => x.k));
