// A description of a property whose parts are only made when they are read, and errors, set methods and lists that make things on the way.
const junk = () => { const l = []; [0, 1].forEach(() => { for (let i = 0; i < 30; i++) l.push([i], { i, s: "x" + i }, () => i, new Set([i]), { mark: "wrong", v: "wrong", a: "wrong" }); }); return l.length + 60; };     // a call from a built-in function is where the tests collect
const d = Object.defineProperty({}, "x", { get enumerable() { junk(); return true; }, get configurable() { junk(); return true; }, get value() { return { v: "v" + junk() }; }, get writable() { junk(); return true; } });
junk(); console.log(d.x.v, JSON.stringify(Object.getOwnPropertyDescriptor(d, "x")));
const e = Object.defineProperty({}, "x", { get get() { const n = "g" + junk(); return () => n; }, get set() { const n = "s" + junk(); return function (x) { this.y = n + x; }; }, get configurable() { return true; } });
junk(); e.x = 1; console.log(e.x, e.y);
const f = Object.defineProperties({}, { get a() { return { get value() { return ["a" + junk()]; }, get writable() { junk(); return false; } }; }, get b() { junk(); return { get value() { return ["b" + junk()]; } }; } }); junk(); console.log(f.a[0], f.b[0]);
const c = Object.create({}, { get a() { return { get value() { return ["c" + junk()]; }, get writable() { junk(); return false; } }; } }); junk(); console.log(c.a[0]);
// The prototype of an error only comes from the function's getter, and the text is asked for afterwards.
const N = function () { }.bind(); Object.defineProperty(N, "prototype", { get() { return { mark: "m" + junk() }; } });
const text = { toString() { junk(); return "text" + junk(); } };
const x = Reflect.construct(Error, [text, { get cause() { junk(); return ["why" + junk()]; } }], N); junk(); console.log(x.mark, x.message, x.cause[0]);
const y = Reflect.construct(AggregateError, [{ *[Symbol.iterator]() { junk(); yield ["one" + junk()]; junk(); yield ["two"]; } }, text], N); junk(); console.log(y.mark, y.message, y.errors.join());
// has() makes things while the set is gone over
const all = new Set([1, 2, 3, 4, 5, 6]), asked = [];
const like = (yes) => ({ size: 99, has(v) { junk(); asked.push(v); return yes(v); }, keys() { return [][Symbol.iterator](); } });
console.log(all.isSubsetOf(like(() => true)), all.isDisjointFrom(like(() => false)), [...all.intersection(like((v) => v & 1))].join(), [...all.difference(like((v) => v & 1))].join(), asked.join(""));
{ const s = new Set([1, 2, 3]), seen = []; const r = s.difference({ size: 99, has(v) { seen.push(v); s.delete(v + 1); s.add(v + 10); junk(); return v === 1; }, keys() { } }); console.log(seen.join(), [...r].join(), [...s].join()); }
{ const s = new Set([1, 2, 3]), seen = []; const r = s.intersection({ size: 99, has(v) { seen.push(v); if (v < 30) { s.delete(v + 1); s.add(v + 10); } junk(); return v !== 1; }, keys() { } }); console.log(seen.join(), [...r].join(), [...s].join()); }
{ const s = new Set([1, 2, 3]), seen = []; const r = s.isDisjointFrom({ size: 99, has(v) { seen.push(v); if (v === 1) { s.clear(); s.add(7); s.add(8); } junk(); return false; }, keys() { } }); console.log(seen.join(), r, [...s].join()); }
// What Array.from and Array.of make goes into a list of the program's, which can be anything
const made = []; const L = function () { return new Proxy({}, { get defineProperty() { junk(); return (t, k, q) => { junk(); made.push(q.value); return true; }; }, set: () => true }); };
Array.from.call(L, [1, 2], (v) => ({ v: "f" + v + junk() })); Array.from.call(L, { length: 1, get 0() { return { v: "h" + junk() }; } }); Array.of.call(L, { v: "o" }); junk(); console.log(made.map((q) => q.v).join());
const A = [1, 2, 3]; A.constructor = { get [Symbol.species]() { junk(); return L; } }; made.length = 0; A.map((v) => ({ v: "m" + v })); A.flatMap((v) => [{ v: "n" + v }]); junk(); console.log(made.map((q) => q.v).join());
console.log("end");
