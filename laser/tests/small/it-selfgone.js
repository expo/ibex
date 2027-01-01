// Getters, setters and iterators that take themselves away while they run.
const junk = () => { let l = []; for (let i = 0; i < 300; i++) l.push({ i, s: "x" + i }); return l.length; };
const o = { get a() { delete this.a; junk(); const me = "still " + this.b; junk(); return me; }, b: "here" }; console.log(o.a, o.a);
const s = { set a(x) { delete this.a; junk(); this.b = "set " + x.v; } }; s.a = { v: "v" + junk() }; console.log(s.b, Object.keys(s).join());
class C { get x() { Object.defineProperty(C.prototype, "x", { value: "later", configurable: true }); junk(); return "first" + this.y; } y = 1; } const c = new C(); console.log(c.x, c.x);
const it = { i: 0, [Symbol.iterator]() { delete this[Symbol.iterator]; junk(); return this; }, get next() { delete this.next; junk(); const k = "k" + junk(); return function () { junk(); return this.i++ < 3 ? { get done() { delete this.done; junk(); return false; }, get value() { delete this.value; junk(); return k + this.w; }, w: "w" } : { done: true }; }; } };
for (const x of it) console.log(x);
const conv = { [Symbol.toPrimitive]() { delete this[Symbol.toPrimitive]; junk(); return "prim"; } }; console.log(`${conv}`, String(conv));
let g = { get next() { g = null; junk(); let n = 0; return () => { junk(); return { done: n++ > 1, value: "g" + n }; }; }, [Symbol.iterator]() { return this; } };
const gone = g; console.log([...(() => { const x = g; return x; })()].join());
{ let list = [1, 2, 3]; const [a, b = (list = null, junk()), ...r] = list.values(); console.log(a, b, r.join()); }
console.log([..."ab"].map((x) => { junk(); return x; }).join());
console.log("end");
