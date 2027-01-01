// The getter is a proxy that only the property knows. Its handler takes the property away and gives no function, and then the message is about that proxy.
const junk = () => { const l = []; for (let i = 0; i < 40; i++) l.push({ i, t: "x".repeat(30) + i }, [i, i], () => i); return l.length; };
const around = (t, h) => { const a = [{ a: 0 }, { a: 1 }, { a: 2 }, { a: 3 }, { a: 4 }, { a: 5 }, { a: 6 }, { a: 7 }, { a: 8 }, { a: 9 }, { a: 10 }, { a: 11 }, { a: 12 }, { a: 13 }, { a: 14 }, { a: 15 }, { a: 16 }, { a: 17 }, { a: 18 }, { a: 19 }, { a: 20 }, { a: 21 }, { a: 22 }, { a: 23 }], p = new Proxy(t, h), b = [{ a: 0 }, { a: 1 }, { a: 2 }, { a: 3 }, { a: 4 }, { a: 5 }, { a: 6 }, { a: 7 }, { a: 8 }, { a: 9 }, { a: 10 }, { a: 11 }, { a: 12 }, { a: 13 }, { a: 14 }, { a: 15 }, { a: 16 }, { a: 17 }, { a: 18 }, { a: 19 }, { a: 20 }, { a: 21 }, { a: 22 }, { a: 23 }]; return p; };
const E = (n, g) => { let r; try { r = "gave " + g(); } catch (e) { r = "threw " + e.name; } console.log(n, r); };
let o; const f = function () { return "f".repeat(20) + 1; };
const hs = { five: { get apply() { delete o.x; junk(); return 5; } } };
const put = (h) => { o = {}; Object.defineProperty(o, "x", { configurable: true, get: around(f, h) }); return o; };
for (const n in hs) E(n, () => Reflect.get(put(hs[n]), "x"));
