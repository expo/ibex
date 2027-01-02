// What a getter or a conversion gives is only held by whoever asked: everything here is made on the way and thrown away again.
const junk = () => { let l = []; for (let i = 0; i < 300; i++) l.push({ i, s: "x" + i }); return l.length; };
const fresh = (x) => ({ toString() { junk(); return "" + x.s; }, valueOf() { junk(); return x.n; } });
const box = (s, n) => fresh({ s, n });
console.log(+box("a", 5), `${box("t", 1)}`, box("a", 5) + box("b", 6), box("a", 5) < box("b", 6), box("x", 7) == 7, { k1: 3 }[box("k1", 0)], "abc".at(box("", 1)), [1, 2, 3].at(box("", 1)));
console.log([1, 2, 3].with(box("", 1), { a: junk() }).length, "abcabc".indexOf(box("c", 0), box("", 3)), [5, 6].join(box("-", 0)), new Date(box("", 5)).getTime(), Math.max(box("", 3), box("", 9)), "a-b".split(box("-", 0)).length, parseInt(box("12", 0)), Number(box("", 8)), BigInt(box("", 8)).toString());
console.log(new Set([1, 2]).union({ get size() { junk(); return box("", 2); }, get has() { junk(); return () => true; }, get keys() { junk(); return () => { junk(); return { get next() { junk(); let i = 0; return () => { junk(); return { value: ["v" + i], done: i++ > 2 }; }; } }; }; } }).size);
console.log(Object.entries(Object.groupBy([1, 2, 3], (x) => box("g" + (x & 1), 0))).join("|"), Object.keys(Object.fromEntries([[box("e1", 0), 1], [box("e2", 0), 2]])).join());
// Errors with a prototype that only the function's getter knows
const f = (C) => new Proxy(function () { }, { get(t, k) { return k === "prototype" ? { mark: "m" + junk(), __proto__: C.prototype } : t[k]; } });
console.log(Reflect.construct(Error, [box("text", 0), { cause: 1 }], f(Error)).mark, Reflect.construct(AggregateError, [[1, 2], box("text", 0)], f(Error)).mark, Reflect.construct(Map, [[[1, 2]]], f(Map)).mark, Reflect.construct(Set, [[1, 2]], f(Set)).mark);
// Handlers with getters: the proxy, the values and the handler's function are all fresh.
const h = new Proxy({}, { get(t, k) { junk(); const f = Reflect[k]; return function (...a) { junk(); return f(...a); }; } });
const p = (t) => new Proxy(t, h);
console.log(p({ a: "g" + junk() }).a, Reflect.set(p({}), "a", { v: junk() }), "a" in p({ a: 1 }), delete p({ a: 1 }).a, Object.keys(p({ a: 1, b: 2 })).join(), Reflect.defineProperty(p({}), "z", { value: { q: junk() } }), Object.getOwnPropertyDescriptor(p({ a: { b: "d" + junk() } }), "a").value.b);
console.log(Object.getPrototypeOf(p({ __proto__: { g: "p" + junk() } })).g, Reflect.setPrototypeOf(p({}), { x: junk() }), Object.isExtensible(p({})), Reflect.preventExtensions(p({})), p(function (a, b) { return a.v + b.v + this.w; }).call({ w: "w" + junk() }, { v: "1" + junk() }, { v: "2" + junk() }), new (p(function (a) { this.r = a.v; }))({ v: "n" + junk() }).r);
const l = Object.assign(p([]), { 0: { a: "first" + junk() }, length: 1 }); console.log(l[0].a, l.length);
class Lists extends Array { constructor(...a) { super(...a); return p(this); } }
console.log(Lists.from([1, 2, 3], (x) => ({ v: "y" + x })).map((x) => x.v).join(), Lists.of({ v: "o" + junk() })[0].v);
console.log("end");
