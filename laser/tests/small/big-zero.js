// A big integer can be zero, and then it is false: in every kind of test, and what is known behind that.
const and = (x, y) => x && y, tb = (x) => typeof x === "bigint" ? (x ? 1 : 2) : 3, nb = (x) => typeof x === "bigint" ? !x : 3, ob = (x) => typeof x === "object" ? 0 : x ? 1 : 2;
const f = (x) => { if (x) return typeof x; return typeof x; }, g = (x) => { if (!x) return x === null || x === undefined ? "none" : typeof x; return 5; };
const w = (x) => { while (x) { x = x - x; if (typeof x !== "bigint") return x; } return x; };
const any = [0n, 1n, -0n, 0, 1, "", "0", null, undefined, [], NaN, 2n ** 70n, 5n - 5n, true, false];
for (let i = 0; i < 300; i++) for (const x of any) { and(x, 1); tb(x); nb(x); ob(x); f(x); g(x); w(x); }
for (const h of [and, tb, nb, ob, f, g, w]) console.log(any.map((x) => { const r = h(x, 7); return typeof r + ":" + String(r); }).join());
