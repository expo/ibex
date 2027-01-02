// The box that a text gets for this call is needed after its key has become a text.
const junk = () => { const l = []; for (let i = 0; i < 40; i++) l.push({ i, t: "x".repeat(30) + i }, [i, i], () => i); return l.length; };
const E = { toString() { junk(); return "far"; } };
Object.defineProperty(Object.prototype, "far", { configurable: true, get() { return 1; } });
const f = (x) => { const a = [{ a: 0 }, { a: 1 }, { a: 2 }, { a: 3 }, { a: 4 }, { a: 5 }, { a: 6 }, { a: 7 }, { a: 8 }, { a: 9 }, { a: 10 }, { a: 11 }, { a: 12 }, { a: 13 }, { a: 14 }, { a: 15 }, { a: 16 }, { a: 17 }, { a: 18 }, { a: 19 }, { a: 20 }, { a: 21 }, { a: 22 }, { a: 23 }], y = Object.prototype.__lookupGetter__.call(x, E), b = [{ a: 0 }, { a: 1 }, { a: 2 }, { a: 3 }, { a: 4 }, { a: 5 }, { a: 6 }, { a: 7 }, { a: 8 }, { a: 9 }, { a: 10 }, { a: 11 }, { a: 12 }, { a: 13 }, { a: 14 }, { a: 15 }, { a: 16 }, { a: 17 }, { a: 18 }, { a: 19 }, { a: 20 }, { a: 21 }, { a: 22 }, { a: 23 }]; return typeof y; };
for (const x of ["t".repeat(30), "u".repeat(30)]) console.log(f(x));
