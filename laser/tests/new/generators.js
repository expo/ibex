// Generators: values in both directions, early ends, and generators that pass on to others.
function* count(n) { for (let i = 0; i < n; i++) yield i }
console.log([...count(4)], Array.from(count(3), x => x * 2));
const g = count(2); console.log(g.next(), g.next(), g.next(), g.next());
function* talk() { const a = yield "first"; console.log("got", a); try { const b = yield a + 1; console.log("got", b) } catch (e) { console.log("caught", e); yield "after error" } finally { console.log("cleanup") } return "end" }
const t = talk(); console.log(t.next("ignored"), t.next(10), t.throw("bad"), t.next(), t.next());
const u = talk(); u.next(); u.next(1); console.log(u.return("early"), u.next());
function* inner() { const x = yield 1; console.log("inner got", x); try { yield 2 } finally { console.log("inner closed") } return "inner result" }
function* outer() { const r = yield* inner(); console.log("r =", r); yield* [10, 20]; yield* "ab"; return 5 }
const o = outer(); console.log(o.next(), o.next("hi"), o.next(), o.next(), o.next(), o.next(), o.next(), o.next());
const o2 = outer(); o2.next(); o2.next(); console.log(o2.return("stop"));
for (const x of outer()) { if (x === 10) break; console.log(x) }
const obj = { *items() { yield this.a; yield this.b }, a: 1, b: 2, [Symbol.iterator]: function* () { yield* this.items(); yield 3 } };
console.log([...obj]); const [p, q] = obj; console.log(p, q, Math.max(...obj));
class Tree { constructor(v, l, r) { this.v = v; this.l = l; this.r = r } *[Symbol.iterator]() { if (this.l) yield* this.l; yield this.v; if (this.r) yield* this.r } }
console.log([...new Tree(4, new Tree(2, new Tree(1), new Tree(3)), new Tree(6))]);
function* fib() { let [a, b] = [0, 1]; for (;;) { yield a; [a, b] = [b, a + b] } }
const first = []; for (const x of fib()) { if (x > 100) break; first.push(x) } console.log(first.join(" "));
console.log(Object.prototype.toString.call(count(1)), typeof count(1).next, count(1)[Symbol.iterator]() !== undefined);
const it = count(3); console.log(it[Symbol.iterator]() === it, count.prototype.isPrototypeOf(it), it instanceof count);
try { new count() } catch (e) { console.log(e.name + ": " + e.message) }
function* args(a, b = a * 2, ...rest) { yield arguments.length; yield [a, b, rest] } console.log([...args(1)], [...args(1, 2, 3, 4)]);
const manual = { [Symbol.iterator]() { let i = 0; return { next() { return { done: i >= 3, value: i++ } }, return() { console.log("closed"); return {} } } } };
for (const x of manual) { if (x == 1) break; console.log(x) }
try { for (const x of manual) throw new Error("in body") } catch (e) { console.log(e.message) }
const [h] = manual; console.log(h, [...manual]);
function f() { for (const x of manual) { if (x == 1) return "ret " + x } } console.log(f());
label: for (const a of [1, 2]) { for (const x of manual) { if (x == 1) continue label; console.log(a, x) } }
const running = (function* () { try { running.next() } catch (e) { yield e.message } })(); console.log(running.next().value);
console.log([...count(5).filter(x => x % 2 == 0).map(x => x * x)], count(10).take(3).toArray(), [...count(10).drop(7)], count(4).reduce((a, b) => a + b), count(4).some(x => x > 2));
