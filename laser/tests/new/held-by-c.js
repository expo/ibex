// What only C knows while a program runs: the object that is turned into a value, and the prototype of something new.
const gone = () => { const l = []; for (let i = 0; i < 50; i++) l.push({ i, t: "t" + i }); return l.length; };
const fresh = (n) => ({ n, get [Symbol.toPrimitive]() { gone(); return undefined; }, get valueOf() { gone(); return () => { gone(); return { not: 1 }; }; }, get toString() { gone(); return function () { gone(); return "n" + this.n; }; } });
const box = { get a() { return fresh(7); } };
console.log(`${box.a}`, box.a + "", Number(box.a), isNaN(box.a), "xn7y".indexOf(box.a), [1, 2].join(box.a), parseInt(box.a, 36), new Date(box.a).getTime());
const list = Array.from({ length: 5 }, (_, i) => fresh(i)); console.log(list.map(String).join(), String([...list]), list.sort().map((x) => x.n).join());
const target = new Proxy(function () {}, { get(t, k) { if (k !== "prototype") return t[k]; const p = Object.create(Error.prototype); p.mark = "mine " + gone(); return p; } });
for (const E of [Error, TypeError, RangeError]) { const e = Reflect.construct(E, [fresh(3), { get cause() { gone(); return 5; } }], target); console.log(e.mark, e.message, e.cause); }
const a = Reflect.construct(AggregateError, [[1, 2], fresh(4)], target); console.log(a.mark, a.message, a.errors.length);
for (const C of [Date, String, Number, Boolean]) { const o = Reflect.construct(C, [fresh(5)], target); console.log(Object.getPrototypeOf(o).mark); }
