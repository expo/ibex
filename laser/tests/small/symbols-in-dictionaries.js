// A symbol as a name in a dictionary with many names.
const d = {}; for (let i = 0; i < 40; i++) d["k" + i] = i; const s = Symbol("s"); const f = (o, k) => o[k];
console.log(f(d, "k7"), f(d, s), f(d, Symbol.iterator)); console.log(s in d, delete d[s], Object.keys(d).length); d[s] = 5; console.log(d[s], Object.keys(d).length, Object.getOwnPropertySymbols(d).length); try { for (const x of d) console.log(x) } catch (e) { console.log(e.name) }
