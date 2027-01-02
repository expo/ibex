// species(): `c = get(o, "constructor")` is a proxy that a getter has made just now; then get(c, Symbol.species) while the handler's `get` is a getter. Nobody holds the receiver.
const litter = () => { const l = []; for (let i = 0; i < 40; i++) l.push({ i, s: "litter " + i }, ["junk" + i, i]); return l.length; };
const alone = (f) => { litter(); const x = f(); litter(); return x; };
const seen = [];
const target = class extends Array {};
const handler = { get get() { litter(); litter(); return (t, k, r) => { seen.push(typeof r, r === null, Object.isExtensible(r), Reflect.getPrototypeOf(r) === Array); return undefined; }; } };
const a = [1, 2, 3];
Object.defineProperty(a, "constructor", { get() { return alone(() => new Proxy(target, handler)); } });
for (let n = 0; n < 3; n++) { try { console.log(a.map((x) => x + 1).join()); } catch (e) { console.log(e.name, e.message); } }
console.log(seen.join());
