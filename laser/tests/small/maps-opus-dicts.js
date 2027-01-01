// Objects as dictionaries: names that are numbers come first and in order, holes, copies, and going over them while they change.
let seed = 99; const rnd = (n) => { seed = (Math.imul(seed, 1103515245) + 12345) & 0x7fffffff; return (seed >>> 8) % n; };
let sum = 0; const add = (t) => { for (let i = 0; i < t.length; i++) sum = (Math.imul(sum, 31) + t.charCodeAt(i)) | 0; };
const name = (n) => { const i = rnd(n); switch (rnd(6)) { case 0: return String(i); case 1: return "n" + i; case 2: return "0" + i; case 3: return String(i * 100003); case 4: return "a longer name " + i; default: return String(4294967290 + i); } };
let bad = 0;
for (const many of [4, 10, 60, 500]) for (let round = 0; round < 6; round++) {
	const d = {}, slow = new Map();                    // beside it: what should be there, in the order in which it came
	const names = () => { const l = [...slow.keys()], isN = (k) => String(k >>> 0) === k && k >>> 0 !== 4294967295; return [...l.filter(isN).sort((a, b) => a - b), ...l.filter((k) => !isN(k))]; };
	for (let i = 0; i < 1200; i++) {
		const k = name(many), what = rnd(10);
		if (what < 6) { d[k] = i; slow.set(k, i); } else if (what < 8) { delete d[k]; slow.delete(k); } else if (d[k] !== slow.get(k) || k in d !== slow.has(k)) { if (bad++ < 5) console.log("differs", many, i, k, d[k], slow.get(k)); }
		if (i % 150 === 149) { const a = Object.keys(d).join(), b = names().join(); if (a !== b && bad++ < 5) console.log("order", many, i, a.slice(0, 200), b.slice(0, 200)); add(a); const c = { ...d }; if (Object.keys(c).join() !== b && bad++ < 5) console.log("copy", many, i); c.more = 1; for (const q in c) sum = (sum + (c[q] | 0)) | 0; }
	}
	let n = 0; for (const k in d) { n++; if (n % 3 === 0) delete d[k]; else if (n % 7 === 0 && n < 100) d["w" + n] = n; } add(Object.keys(d).join()); add(String(n));
	const e = {}; for (let i = 300; i > 0; i -= 3) e[i] = i; for (let i = 0; i < 300; i += 2) delete e[i]; for (let i = 0; i < 40; i++) e[i * 5] = -i; add(Object.keys(e).join()); let t = ""; for (const k in e) t += k + ":" + e[k] + ","; add(t); add(JSON.stringify(e)); add(Object.entries(e).join());
}
console.log(sum, bad);
