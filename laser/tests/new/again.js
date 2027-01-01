// Built-ins that call one function again and again, with elements and functions that change in between
const log = (...a) => console.log(...a.map((x) => JSON.stringify(x)));
class P { constructor(x, y) { this.x = x; this.y = y; } sum() { return this.x + this.y; } }
const ps = []; for (let i = 0; i < 50; i++) ps.push(new P(i, i * 2));
const sum = (a, p) => a + p.sum();
log(ps.reduce(sum, 0), ps.reduceRight(sum, 0), ps.map((p) => p.x).length, ps.flatMap((p) => [p.x, p.y]).length);
// something else among them, in the middle
const mixed = [...ps]; mixed[20] = { x: "a", y: "b", sum() { return "s"; } }; mixed[30] = { sum: () => 7 };
log(mixed.reduce(sum, 0), mixed.flatMap((p) => [p.x, [p.y]]).slice(38, 64), mixed.map((p) => p.sum()).slice(18, 33), mixed.filter((p) => p.x > 3).length);
// the function changes what it goes over
const grow = [1, 2, 3]; log(grow.map((x) => { grow.push(x); return x * 2; }), grow, grow.reduce((a, x, i) => { if (i === 1) grow.length = 4; return a + x; }, 0), grow);
const kind = ps.slice(); log(kind.reduce((a, p, i) => { if (i === 10) { p.extra = 1; delete kind[12].x; } return a + (p.x ?? 1000); }, 0));
// a class that is called as a function, one that throws, and something that is no function
for (const f of [class A {}, 5, () => { throw new Error("no"); }]) for (const m of ["map", "reduce", "flatMap", "forEach"]) try { [1, 2, 3][m](f); log("no error"); } catch (e) { log(m, e.constructor.name); }
// a function with variables of its own around it, which change
let n = 0; const count = (k) => (a, x) => { n += k; k++; return a + x * n; }; log([1, 2, 3, 4].reduce(count(1), 0), [5, 6].reduce(count(2), 1), n);
const rec = (l) => l.reduce((a, x) => a + (Array.isArray(x) ? rec(x) : x), 0); log(rec([1, [2, [3, [4, [5]]], 6], 7]));
// flat and flatMap: places without a value, inherited ones, a class of the program, deeper lists
const h = [1, , 3]; log([h, [], [4], 5, [[6]]].flat(), [h, [, ,], [7]].flatMap((x) => x), [[[1, [2]]], [3]].flat(1), [[[1, [2]]], [3]].flat(Infinity), [1, 2].flatMap((x) => [x, , [x]]).length);
Object.prototype[1] = "inherited"; log([h, [8]].flat()); delete Object.prototype[1];
class L extends Array {} const l = L.from([[1, 2], [3]]); log(l.flat() instanceof L, l.flat(), l.flatMap((x) => x) instanceof L);
const seen = []; class Q extends Array { static get [Symbol.species]() { return function () { return new Proxy([], { defineProperty(t, k, d) { seen.push(k); return Reflect.defineProperty(t, k, d); } }); }; } }
Q.from([[1, , 3], [4]]).flat(); log(seen);
// lists that sets and maps are made of, and iterators of the program
log([...new Set([3, 1, 3, , undefined, "3", NaN, NaN, 0, -0])], [...new Map([[1, 2], [1, 3], ["a", null]])], new Set("héé").size);
const own = [1, 2, 3]; own[Symbol.iterator] = function* () { yield 9; yield 8; }; log([...new Set(own)]);
try { new Map([[1, 2], 3]); } catch (e) { log(e.constructor.name); }
const late = [[1, 1]]; const m = new Map(); Object.defineProperty(late[0], 0, { get() { if (late.length < 4) late.push([late.length, 0]); return 5; } }); for (const [k, v] of new Map(late)) m.set(k, v); log([...m]);
log([..."ba"].sort((a, b) => a < b ? -1 : 1), ps.toSorted((a, b) => b.x - a.x)[0].x, mixed.slice(18, 22).sort((a, b) => String(a.y) < String(b.y) ? 1 : -1).map((p) => p.y));
