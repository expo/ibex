// Object.getPrototypeOf, isPrototypeOf and Object.isFrozen for things of every sort.
const out = [], log = (...l) => out.push(l.map((x) => typeof x === "string" ? x : JSON.stringify(x) ?? "undefined").join(" "));
class A { #p = 1; constructor() { this.a = 1; } } class B extends A { b = 2; }
const none = Object.create(null), deep = Object.create(Object.create({ top: 1 })), traps = [];
const proxy = new Proxy({ q: 1 }, { getPrototypeOf(t) { traps.push("proto"); return A.prototype; }, isExtensible(t) { traps.push("ext"); return Reflect.isExtensible(t); } });
const over = Object.create(proxy), fn = () => 1, all = [{}, { x: 1 }, none, deep, [], [1], fn, new A(), new B(), new Map(), /x/, new Date(0), new Error("e"), Object, A, B, Object.prototype, Promise.resolve(), Symbol.prototype, new Uint8Array(1), over];
const name = (p) => p === null ? "null" : p === undefined ? "undefined" : [...["Object", "Array", "Function", "Map", "RegExp", "Date", "Error", "Promise", "Uint8Array"].filter((n) => globalThis[n].prototype === p), p === A.prototype ? "A" : "", p === B.prototype ? "B" : "", p === A ? "classA" : ""].join("") || "other";
const plain = (v) => { const p = v !== null && typeof v === "object" ? Object.getPrototypeOf(v) : undefined; if (p === undefined) return false; return p == null || p.isPrototypeOf(Object); };
const up = (p, v) => p.isPrototypeOf(v), of = (v) => Object.getPrototypeOf(v), frozen = (v) => Object.isFrozen(v), bad = (f) => { try { return f(); } catch (e) { return e.constructor.name; } };
let n = 0;
for (let r = 0; r < 200; r++) for (const v of all.slice(0, 20)) { n += plain(v) + up(Object.prototype, v) + up(A.prototype, v) + (of(v) === null) + frozen(v); }
log(n, all.map((v) => name(of(v))).join()); log(all.map((v) => +plain(v)).join(""), all.map((v) => +up(Object.prototype, v)).join(""), all.map((v) => +up(A.prototype, v)).join(""), all.map((v) => +up(Function.prototype, v)).join(""));
log([1, "t", true, null, undefined, 5n, Symbol()].map((v) => bad(() => up(Object.prototype, v))).join(), [1, "t", true, null, undefined, 5n].map((v) => bad(() => name(of(v)))).join(), bad(() => Object.prototype.isPrototypeOf.call(undefined, {})), Object.prototype.isPrototypeOf.call(1, {}));
log(name(of(proxy)), up(A.prototype, proxy), up(A.prototype, over), up(Object.prototype, over), traps.length); traps.length = 0; log(frozen(proxy), traps.join());
const shapes = () => [{}, { a: 1 }, { a: 1, b: { c: 1 } }, [1, 2], [, 1], Object.create(null), { get g() { return 1; } }, { [Symbol("s")]: 1 }, new A(), { 1: 1, z: 2 }, () => 1];
for (const [k, f] of Object.entries({ none: (x) => x, freeze: Object.freeze, seal: Object.seal, prevent: Object.preventExtensions, one: (x) => (Object.defineProperty(x, "a", { value: 1, writable: false, configurable: false, enumerable: true }), Object.preventExtensions(x)) })) { const l = shapes().map(f); for (let i = 0; i < 40; i++) l.map(frozen); log(k, l.map((x) => +frozen(x)).join(""), l.map((x) => +Object.isSealed(x)).join("")); }
{ const o = Object.preventExtensions({ a: 1, b: 2 }); delete o.a; delete o.b; log(frozen(o)); const p = Object.preventExtensions({ a: 1 }); Object.defineProperty(p, "a", { writable: false }); log(frozen(p)); Object.defineProperty(p, "a", { configurable: false }); log(frozen(p)); }
{ const was = Object.getPrototypeOf; Object.getPrototypeOf = () => "mine"; log(of({})); Object.getPrototypeOf = was; const a = {}; Object.setPrototypeOf(a, B.prototype); log(name(of(a)), up(A.prototype, a), up({ isPrototypeOf: 1 }.constructor.prototype, a), bad(() => up({ isPrototypeOf: 1 }, a)), up({ isPrototypeOf: (x) => x === a }, a)); }
console.log(out.join("\n"));
