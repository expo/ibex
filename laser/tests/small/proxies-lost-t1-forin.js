// still() in run.c: q is a proxy that a getPrototypeOf trap has made just now. own(q, key) runs a trap, then proxy_proto(q) asks the same q again.
const litter = () => { const l = []; for (let i = 0; i < 40; i++) l.push({ i, s: "litter " + i }, ["junk" + i, i]); return l.length; };
const alone = (f) => { litter(); const x = f(); litter(); return x; };
const last = { a: 1, b: 2, c: 3 };
const handler = { getOwnPropertyDescriptor() { litter(); litter(); return undefined; }, getPrototypeOf() { return last; } };
const target = {}, first = new Proxy({}, { getPrototypeOf() { return alone(() => new Proxy(target, handler)); } });
const go = () => { const l = []; for (const k in first) l.push(k); return l.join(); };
for (let n = 0; n < 3; n++) { try { console.log(go()); } catch (e) { console.log(e.name, e.message); } }
