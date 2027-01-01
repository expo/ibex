// Iterators with their helpers, and who closes what.
const log = [], say = (...a) => log.push(a.join(" ")), flush = t => { console.log(t + ":", log.join(", ")); log.length = 0; };
class Count { constructor(n) { this.n = n; this.i = 0; } next() { return this.i < this.n ? { done: false, value: this.i++ } : { done: true }; } return() { say("closed at " + this.i); return {}; } [Symbol.iterator]() { return this; } }
Object.setPrototypeOf(Count.prototype, Iterator.prototype);
say(new Count(5).map(x => x * 2).toArray()); say(new Count(9).filter(x => x % 2).take(2).toArray()); say(new Count(9).drop(6).toArray()); say(new Count(3).flatMap(x => [x, x]).toArray()); flush("helpers");
say(new Count(5).reduce((a, b) => a + b)); say(new Count(5).some(x => x === 2)); say(new Count(5).every(x => x < 2)); say(new Count(5).find(x => x > 2)); new Count(2).forEach((x, i) => say("each", x, i)); flush("ends");
try { new Count(5).map(x => { throw new Error("no"); }).next(); } catch (e) { say(e.message); } try { new Count(5).take(-1); } catch (e) { say(e.name); } try { new Count(5).take(NaN); } catch (e) { say(e.name); } try { new Count(3).flatMap(x => x).next(); } catch (e) { say(e.name); } flush("mistakes");
{ const m = new Count(5).map(x => x); m.next(); m.return(); say(JSON.stringify(m.next())); } flush("a helper that is closed");
{ const f = Iterator.from({ next() { return { done: false, value: 1 }; }, return() { say("own return"); return {}; } }); say(f.next().value, f instanceof Iterator); f.return(); say([...Iterator.from([1, 2, 3])]); } flush("from");
function* g() { try { const x = yield 1; say("got " + x); yield* inner(); } finally { say("g ends"); } } function* inner() { try { yield 2; yield 3; } finally { say("inner ends"); } }
{ const i = g(); i.next(); say(i.next("hello").value); say(JSON.stringify(i.return(9))); say(JSON.stringify(i.next())); } flush("generators");
{ const i = g(); i.next(); i.next(); try { i.throw(new Error("in")); } catch (e) { say(e.message); } } flush("throw goes through");
{ const a = [1, 2, 3], i = a[Symbol.iterator](); i.next(); a.push(4); say([...i]); a.push(5); say(JSON.stringify(i.next())); } flush("arrays that grow");
{ const m = new Map([[1, "a"], [2, "b"], [3, "c"]]); const seen = []; for (const [k, v] of m) { seen.push(k + v); if (k === 1) { m.delete(2); m.set(4, "d"); } } say(seen); } flush("maps that change");
{ const old = Array.prototype[Symbol.iterator]; Array.prototype[Symbol.iterator] = function* () { say("mine"); yield* { [Symbol.iterator]: () => old.call(this) }; }; const [p, q] = [7, 8]; say(p, q, Math.max(...[1, 5, 2])); for (const x of [6]) say(x); Array.prototype[Symbol.iterator] = old; const [r] = [9]; say(r); } flush("another iterator for arrays");
{ const e = Object.entries({ x: 1, y: 2 }), m = new Map(e), s = new Set([1, 1, 2]); say(m.size, s.size, [...m.keys()], [...s]); say(Object.fromEntries(m).y, new Map([..."ab"].map((c, i) => [c, i])).get("b")); } flush("made from others");
say([..."a\u{1F600}b"].length, Array.from("\u{1F600}x").length); flush("text goes by characters");
say(Array.from({ length: 3 }, (_, i) => i * i), Array.from(new Set([3, 3, 4]), x => x + 1), Array.of(7, 8)); flush("Array.from");
