// Prototypes, property descriptors, getters, for-in, and everything on Object and Reflect.
const base = { greet() { return "hi " + this.name }, name: "base" }; const o = Object.create(base, { name: { value: "o", enumerable: true }, hid: { value: 1 } });
console.log(o.greet(), Object.getPrototypeOf(o) === base, o.hid, Object.keys(o), o.hasOwnProperty("greet"), "greet" in o, Object.hasOwn(o, "hid"));
try { o.name = "x" } catch (e) { console.log(e.name + ": " + e.message) }
const names = []; for (const k in o) names.push(k); console.log(names);
const acc = { get full() { return this.a + " " + this.b }, set full(v) { [this.a, this.b] = v.split(" ") }, a: "x", b: "y" }; acc.full = "p q"; console.log(acc.full, acc.a, acc);
const d = {}; Object.defineProperty(d, "ro", { value: 1, writable: false, enumerable: false, configurable: false }); Object.defineProperty(d, "g", { get() { return 5 }, configurable: true, enumerable: true });
console.log(Object.getOwnPropertyDescriptor(d, "ro"), Object.getOwnPropertyDescriptors(d).g.get.name, d, Object.getOwnPropertyNames(d));
try { Object.defineProperty(d, "ro", { value: 2 }) } catch (e) { console.log(e.name + ": " + e.message) }
const fr = Object.freeze({ a: 1, n: { b: 2 } }); try { fr.a = 2 } catch (e) { console.log(e.name + ": " + e.message) } fr.n.b = 3; console.log(fr, Object.isFrozen(fr), Object.isSealed(fr), Object.isExtensible(fr));
const se = Object.seal({ a: 1 }); se.a = 5; try { se.b = 1 } catch (e) { console.log(e.message) } try { delete se.a } catch (e) { console.log(e.message) } console.log(se);
console.log(Object.entries({ b: 1, a: 2, 1: "one", 0: "zero" }), Object.fromEntries([["x", 1], ["y", 2]]), Object.assign({ a: 1 }, null, { b: 2 }, "hi"));
const s = Symbol("sy"), t = Symbol.for("reg"); const so = { [s]: 1, [t]: 2, z: 3 }; console.log(so, Object.getOwnPropertySymbols(so), s.toString(), s.description, Symbol.keyFor(t), t === Symbol.for("reg"), Reflect.ownKeys(so));
console.log(Object.is(NaN, NaN), Object.is(0, -0), Object.groupBy([1, 2, 3], x => x % 2 ? "odd" : "even"));
console.log(Reflect.has({ a: 1 }, "a"), Reflect.get({ get x() { return this.y } }, "x", { y: 7 }), Reflect.apply(Math.max, null, [1, 2]), Reflect.construct(Date, [0]).getTime(), Reflect.getPrototypeOf([]) === Array.prototype);
const proto = { __proto__: base, own: 1 }; console.log(proto.greet(), Object.getPrototypeOf(proto) === base, { "__proto__": null } instanceof Object, { ["__proto__"]: 1 });
console.log([1, 2].toString(), {}.toString(), Object.prototype.toString.call(null), Object.prototype.toString.call([]), Object.prototype.toString.call(() => 1), Object.prototype.toString.call(new Date(0)), Object.prototype.toString.call(/x/));
const { a, ...rest } = { a: 1, b: 2, c: 3 }; const { x: { y: deep = 9 } = {} } = {}; console.log(a, rest, deep);
const key = "dyn"; const comp = { [key]: 1, [key + 1]: 2, [`${key}x`]() { return 3 } }; console.log(comp.dyn, comp.dyn1, comp.dynx(), comp.dynx.name);
let cnt = 0; const once = { get v() { cnt++; return cnt } }; once.v; once.v; console.log(cnt, once?.v, once?.["v"], once.nope?.x.y.z, once.nope?.());
function fnp() {} fnp.extra = 1; fnp.prototype.m = 2; console.log(fnp.extra, new fnp().m, Object.keys(fnp), fnp.name, fnp.length, (function (a, b, ...c) {}).length, (() => {}).name);
const bound = function (a, b) { return [this.v, a, b] }.bind({ v: 1 }, 2); console.log(bound(3), bound.name, bound.length, fnp.call.name, Math.max.apply(null, [3, 9, 2]));
for (const k in "ab") console.log(k); for (const k in [7, 8]) console.log(k, typeof k);
const arrLike = { length: 2, 0: "a", 1: "b" }; console.log(Array.prototype.map.call(arrLike, x => x + x), Array.from(arrLike), Array.prototype.slice.call(arrLike, 1));
function args() { return [arguments.length, arguments[1], [...arguments], Array.prototype.slice.call(arguments, 1), typeof arguments] } console.log(args(1, 2, 3));
console.log(delete arrLike[0], arrLike, delete arrLike.zzz); var u; console.log(typeof u, typeof undeclared, typeof null, void 0);
console.log(JSON.stringify({ a: [1, { b: undefined, c: () => 1, d: null }], e: new Date(0), f: NaN, toJSON: undefined }), JSON.stringify("\u2028\ud800"), JSON.stringify({ a: 1, b: [1, 2] }, null, 2), JSON.parse('{"a":[1,2,{"b":null}]}', (k, v) => typeof v == "number" ? v + 1 : v));
const w = new WeakMap(); w.set(o, "weak"); console.log(w.get(o), w.has({}), new WeakSet([o]).has(o), new WeakRef(o).deref() === o);
label: { console.log("in"); if (cnt) break label; console.log("never") }
switch (3) { case 1: console.log(1); default: console.log("def"); case 2: console.log(2); break; case 4: console.log(4) }
