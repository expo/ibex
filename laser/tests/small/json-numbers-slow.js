// Decimals with 24 digits that lie next to the middle between two doubles: each takes some ten microseconds, more than 20 times as long as before.
const l = []; for (let i = 0; i < 40000; i++) { const e = -1074 + i % 7, t = String(((1n << 53n) + BigInt(i % 500) * 2n + 1n) * 5n ** BigInt(-e)); l.push(t[0] + "." + t.slice(1, 24) + "e" + (e + t.length - 1)); }
const text = "[" + l.join() + "]"; let best = Infinity, sum = 0; for (let k = 0; k < 3; k++) { const a = Date.now(); const r = JSON.parse(text); best = Math.min(best, Date.now() - a); sum = r.length + (r[7] === Number(l[7]) ? 1 : 0); }
console.log(sum, best < 200 ? "soon" : "slow");
