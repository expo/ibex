let seen = "";
const p = Array.prototype, all = new Map();
const f = (...a) => a.length, a = [0, , , 3], ways = { call: () => f(...a), list: () => [...a], make: () => new Array(...a), two: () => f(1, ...a, ...a) }, keys = Object.keys(ways), names = Object.values(ways);
Object.defineProperty(p, 1, { configurable: true, get() { seen += "one "; throw new Error("x"); } });
Object.defineProperty(p, 2, { configurable: true, get() { seen += "two "; return 2; } });
for (let i = 0; i < 4; i++) { seen = ""; try { names[i](); seen += "no throw"; } catch (e) { seen += e.message; } all.set(keys[i], seen); }
delete p[1]; delete p[2]; for (const k of keys) console.log(k, all.get(k));
const b = [1, 2]; console.log([...b, b.push(3)].join(), f(...b, b.push(4)), Object.keys({ ...b, x: b.push(5) }).length);
const o = { n: 1 }, q = { ...o, id: o.n++, m: o.n }; console.log(JSON.stringify(q), JSON.stringify({ ...o, id: o.n++ }));
