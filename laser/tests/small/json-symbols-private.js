// Symbols in JSON, and private names on objects that do not have them.
const sym = Symbol("desc"); const show = (x) => { console.log(JSON.stringify(x)) };
show([sym]); show({ key: sym }); console.log(JSON.stringify(sym)); const m = { a: sym, b: 1 }; show(m); show([undefined, () => 1, sym]); show([[sym], { a: () => 1, c: 2 }]);
class A { static #p = 1; static get(o) { return o.#p } static #m() { return 2 } static call(o) { return o.#m() } } class B extends A {}
const t = (f) => { try { console.log(f()) } catch (e) { console.log(e.name) } };
t(() => A.get(A)); t(() => A.get(B)); t(() => A.call(A)); t(() => A.call(B)); t(() => A.get({}));
class C { #x = 1; static has(o) { return #x in o } static set(o) { o.#x = 5; return o.#x } get v() { return this.#x } } t(() => C.has(new C())); t(() => C.has({})); t(() => C.set(new C())); t(() => C.set({})); t(() => C.prototype.v);
