// The same in still() in run.c: the key of a name that `ownKeys` gave, while a getPrototypeOf trap runs between two questions for it.
const litter = () => { const l = []; for (let i = 0; i < 40; i++) l.push({ i, s: "litter " + i }, ["junk" + i, i]); return l.length; };
const name = (n) => ("xxxxx" + "a long name of something ".repeat(15) + n).slice(5);
const names = [name(1), name(2)], seen = [];
const above = new Proxy({}, { ownKeys() { return names; }, getOwnPropertyDescriptor(t, k) { seen.push(k === names[0] || k === names[1]); return { value: 1, enumerable: true, configurable: true }; } });
const first = new Proxy({}, { getPrototypeOf() { litter(); litter(); return above; } });
const go = () => { const l = []; for (const k in first) l.push(k === name(1) || k === name(2)); return l.join(); };
for (let n = 0; n < 3; n++) { try { console.log(go()); } catch (e) { console.log(e.name, e.message); } }
console.log(seen.join());
