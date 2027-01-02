// Private names, loops and lengths when an object changes its form in the middle.
class A { constructor(k) { this[k] = 1 } } class B extends A { #x = 5; #m() { return this.#x + 1 } get x() { return this.#x } call() { return this.#m() } bump() { return ++this.#x } }
const b = new B("dyn"); console.log(b.x, b.call(), b.bump(), b, Object.keys(b));
class P { #p = 1; #q() { return this.#p } get v() { return this.#q() } add(k, v) { this[k] = v; return this } } const p = new P(); console.log(p.v, p.add("k", 2).v, p);
class R { constructor(o) { return o } } class T extends R { #z = 1; #w() { return this.#z } static get(o) { return o.#w() } } const o = {}; new T(o); console.log(T.get(o)); try { new T(o); console.log("nothing") } catch (e) { console.log(e.name) }
const list = [1, 2, 3]; let s = ""; for (const x of list) { if (x === 1) { list.extra = 1; list[1] = "two" } s += x } console.log(s, list);
const a2 = [1, 2, 3]; let calls = 0; try { a2.length = { valueOf() { calls++; a2.push("x"); return 2 } } } catch (e) { console.log(e.name) } console.log(calls, a2);
