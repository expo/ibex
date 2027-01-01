var odd = false;

class Range { constructor(a, b) { this.a = a; this.b = b; } [Symbol.iterator]() { return new Steps(this.a, this.b); } }
class Steps { constructor(a, b) { this.i = a; this.b = b; } next() { return this.i < this.b ? { value: this.i++, done: false } : { value: undefined, done: true }; } return() { closed++; return {}; } }
let closed = 0;
function total(it) { let s = 0; for (const x of it) s += x; return s; }
function upTo(it, n) { let s = 0; for (const x of it) { if (x === n) break; s += x; } return s; }
function sums(l) { let s = 0; for (let i = 0; i < l.length; i++) s += l[i]; return s; }
function past(l, n) { let s = 0, u = 0; for (let i = 0; i < n; i++) { const x = l[i]; if (x === undefined) u++; else s += x; } return s + u * 1000; }
function find(l, x) { let i = 0; while (l[i] !== x && l[i] !== undefined) i++; return i; }
let s = 0; for (let i = 0; i < 2000; i++) s += total(new Range(0, 10)) + upTo(new Range(0, 10), 5) + sums([1, 2, i]) + past([i, 1, 2], 3) + find([4, 5, i], 5);
console.log(s, closed);
if (odd) {
  const show = f => { try { console.log(f()); } catch (e) { console.log(String(e).replace(/^TypeError: .* is not iterable/, "TypeError: not iterable")); } };
  for (let i = 0; i < 300; i++) s += past([i, 1], 50) + find([i, i + 1, i + 2], -1) + sums([1, , 3]);
  console.log(s); show(() => sums([1, , 3])); show(() => sums(["a", 1])); show(() => sums([1, null, {}]));
  const its = {
    getters: { [Symbol.iterator]: () => { let i = 0; return { next: () => ({ get done() { return i > 3; }, get value() { return i++; } }) }; } },
    loose: { [Symbol.iterator]: () => { let i = 0; return { next: () => i++ < 3 ? { value: i } : { done: 1 } }; } },
    notobject: { [Symbol.iterator]: () => ({ next: () => 5 }) }, nonext: { [Symbol.iterator]: () => ({}) }, noiter: {},
    throws: { [Symbol.iterator]: () => { let i = 0; return { next() { if (i > 2) throw new Error("at " + i); return { value: i++, done: false }; }, return() { closed += 100; } }; } },
    badvalue: { [Symbol.iterator]: () => { let i = 0; return { next: () => ({ done: i > 1, get value() { if (i++ > 0) throw new RangeError("value"); return 1; } }), return() { closed += 1000; } }; } },
    texts: { [Symbol.iterator]: () => ["a", "b"].values() }, gen: (function* () { try { yield 1; yield 2; yield 5; yield 9; } finally { closed += 10000; } })(), set: new Set([1, 5, 7]), text: "xyz", list: [1, 2, 5, , 8], typed: new Int16Array([3, 5, -4]), proxy: new Proxy([1, 5, 6], {}),
  };
  for (let k = 0; k < 3; k++) for (const n in its) { show(() => n + total(its[n])); show(() => n + upTo(its[n], 5)); console.log(closed); }
  const own = new Range(0, 5); own[Symbol.iterator] = function* () { yield* [1, 2, 3]; }; show(() => total(own));
  const l = [1, 2, 3, 4]; show(() => { let s = 0; for (const x of l) { s += x; if (x === 2) l.length = 3; if (x === 3) l.push(10); } return s; });
}
let t = 0; for (let i = 0; i < 200; i++) t += sums([i, 1, 2]) + past([i, 1, 2], 4) + total([1, 2]); console.log(t);
