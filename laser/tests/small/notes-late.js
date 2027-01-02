// What is put on prototypes, built-in objects, the global object and single objects after they were made, under names of every kind: `hung`, `added`, `global` and `pair` in the notes
const names = ["plain", "$", "_9", "é", "ñandú", "with space", "line\nend", "car\rret", "nul\0l", "", "日本", "\ud83d", "😀", "x".repeat(80), "x".repeat(81), "12", "1e3", "a-b"];
class A { a = 1; } class B { b = 1; } class C { c = 1; } class D { d = 1; } class E { e = 1; } class F { f = 1; } class G { g = 1; } class H { h = 1; } class I { i = 1; }
const s1 = Symbol("one"), s2 = Symbol("two");
A.prototype.later = 1; A.prototype.later = 2; Object.defineProperty(A.prototype, "later", { get() { return 3; }, configurable: true }); A.prototype.second = 5; A.prototype[s1] = 4; Object.defineProperty(A.prototype, s2, { value: 6 });
console.log(new A().later, new A()[s1], new A()[s2], new A().second);
B.prototype[0] = 1; console.log(new B()[0]);
C.prototype["a b"] = 1; console.log(new C()["a b"]);
Object.defineProperties(D.prototype, Object.getOwnPropertyDescriptors(Array.prototype)); console.log(typeof new D().map, Reflect.ownKeys(D.prototype).length > 30);   // with symbols that no place of this program has had
Object.defineProperties(E.prototype, Object.getOwnPropertyDescriptors(Map.prototype)); console.log(Object.prototype.toString.call(new E()));
Object.defineProperty(F.prototype, "fixed", { value: 1 }); try { new F().fixed = 2; } catch (e) { console.log(e.constructor.name); } console.log(new F().fixed);
const hung = {}; for (const n of names) { class K { k = n; } K.prototype[n] = n; hung[n] = new K()[n]; } console.log(Object.keys(hung).length);

// Getters and setters that single objects of a class get, more than there is room for
const g = new G(); for (const n of names) Object.defineProperty(g, n, { get() { return n.length; }, configurable: true }); console.log(names.map(n => g[n]));
for (let i = 0; i < 300; i++) Object.defineProperty(new H(), "p" + i % 290, { get() { return i; } });
Object.defineProperty(new I(), s1, { get() { return 1; } }); Object.defineProperty(Object.create(null), "x", { get() { return 1; } }); Object.defineProperty({}, "x", { get() { return 1; } }); Object.defineProperty([], "x", { get() { return 1; } });

for (const n of names) { Array.prototype[n] = n; globalThis["g" + n] = n; String.prototype[n] = 1; } console.log([][names[3]], globalThis["g" + names[4]], "".plain);
globalThis[s1] = 2; Array.prototype[s1] = 3; Array.prototype[7] = 1; Object.prototype.shown = 1; console.log([][s1], [][7], {}.shown);
for (const n of [...names, 7, s1]) { delete Array.prototype[n]; delete String.prototype[n]; } delete Object.prototype.shown; for (const n of names) delete globalThis["g" + n];
console.later = 1; console.log(console.later, globalThis["gplain"]);

// The prototype of a class that was made again, and fields of objects of both
const made = []; for (let i = 0; i < 3; i++) { class Again { constructor() { this.v = i; } } Again.prototype.w = i; made.push(new Again()); } made[0].v = "text"; made[2].v = null; made[1].extra = 1.5; made[0].extra = {}; made[2].extra = []; console.log(made.map(x => [x.v, x.w, typeof x.extra]));
