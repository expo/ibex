// for-of over generators whose values compiled code knows, and over some that end in other ways.
class Path { stack = []; constructor(n) { for (let i = 0; i < n; i++) this.stack.push(i % 3 ? { id: i } : [i]) }
  *#up() { const { stack: s } = this; for (let i = s.length - 1; i >= 0; i -= 2) Array.isArray(s[i]) || (yield s[i]) }
  find(f) { for (const x of this.#up()) if (f(x)) return x }
  has(f) { for (const x of this.#up()) if (f(x)) return true; return false }
  all() { return [...this.#up()].length } }
let n = 0; for (let i = 0; i < 600; i++) { const p = new Path(i % 23); n += (p.find(x => x.id < 6)?.id ?? 100) + p.has(x => x.id === 11) + p.all() } console.log(n);
function* throwing(k) { try { for (let i = 0; ; i++) { if (i === k) throw new Error("at " + i); yield i } } finally { log.push("closed " + k) } } let log = [];
function sum(g, most) { let s = 0; for (const x of g) { s += x; if (s > most) break } return s }
for (let i = 0; i < 40; i++) { try { log.push(sum(throwing(i % 9), i)) } catch (e) { log.push(e.message) } } console.log(log.join());
function* odd(k) { for (let i = 0; i < k; i++) yield i % 50 === 49 ? "s" + i : i; return 99 } function join(g) { let r = "", c = 0; for (const x of g) { if (typeof x === "string") r += x; else c += x } return r + c }
console.log(join(odd(20)), join(odd(120)), join(odd(0)), join(odd(51)));
function* tree(d) { if (d > 0) { yield* tree(d - 1); yield d; yield* tree(d - 1) } } let t = 0; for (const x of tree(9)) t = (t * 7 + x) % 100003; console.log(t);
const g = odd(5); g.next(); let c = 0; for (const x of g) { c += x; if (x === 2) break } console.log(c, g.next().done, [...g].length);
function* self() { try { for (const x of it) yield x } catch (e) { yield e.constructor.name } } const it = self(); for (const x of it) console.log(x);
const own = { i: 0, [Symbol.iterator]() { return this }, next() { return { done: this.i > 3, value: this.i++ } } }; console.log(sum(own, 100), sum(new Map([[1, 2]]).keys(), 9), sum([1, 2, 3], 5));
const gp = Object.getPrototypeOf(Object.getPrototypeOf(odd(1))), next = gp.next; let calls = 0; gp.next = function (v) { calls++; return next.call(this, v) }; console.log(join(odd(7)), calls); gp.next = next; console.log(join(odd(7)), calls);
