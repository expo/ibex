// `return o.v` in a `try`: what the getter, or the handler of a proxy, throws is caught there, also when compiled code gives up right before it.
// Only STRESS=1 shows it: the interpreter had a shorter way for a place with nothing but that, and it went past the `catch`.
class D { constructor(x) { this.x = x } get v() { throw new RangeError("below") } }
class A { constructor(x) { this.w = x } get v() { return this.w } }
class Q { constructor(x) { this.q = x } get g() { return this.q } }
function h1(q, o) { try { q.g; return o.v; } catch (e) { return "c" + e.message; } }
function h2(q, o) { try { q.q; return o.v; } catch (e) { return "c" + e.message; } }
function h3(q, o) { q.g; try { return o.v; } catch (e) { return "c" + e.message; } }
function h4(q, o, f) { try { f(q); return o.v; } catch (e) { return "c" + e.message; } }
function h5(q, o) { try { q[0]; return o.v; } catch (e) { return "c" + e.message; } }
function h6(q, o) { try { q.q = 5; return o.v; } catch (e) { return "c" + e.message; } }
const fs = [h1, h2, h3, h4, h5, h6], qs = () => [new Q(1), new Q("a"), { q: 2, get g() { return "own" } }, { __proto__: new Q(3) }, [1], new Proxy(new Q(9), {})];
function all(tag) { for (const f of fs) { const r = []; for (const q of qs()) for (const o of [new D(1), new A(2), { v: 3 }, { __proto__: new D(4) }]) { try { r.push(f(q, o, (x) => x.g)); } catch (e) { r.push("LOST " + e.message); } } console.log(tag, f.name, r.join()); } }
all("fresh"); all("again");
Object.defineProperty(Q.prototype, "g", { get() { return "changed" } }); all("changed");
Q.prototype.extra = 1; Object.setPrototypeOf(A.prototype, { z: 1 }); all("moved");
Object.defineProperty(D.prototype, "v", { get() { throw new TypeError("other") } }); all("other");
function get1(o) { try { return o.v; } catch (e) { return "c" + e.message; } }
function get2(o, k) { try { return o[k]; } catch (e) { return "c" + e.message; } finally { calls++; } }
function put1(o, x) { try { o.v = x; return; } catch (e) { calls += 100; } }
let calls = 0; const p = new Proxy({}, { get(t, k) { throw new TypeError("get " + String(k)) }, set() { throw new TypeError("set") } });
for (let i = 0; i < 8; i++) { put1(p, i); console.log(get1(new D(i)), get1(p), get1({ v: i }), get2(p, "v"), get2(new D(i), "v"), get2([i], 0), calls); }
