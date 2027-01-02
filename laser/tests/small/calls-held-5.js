// Things that compiled code hands over once and never had for itself: they come out of a list, and nobody else has them. What it made itself it holds until the end of the function.
const junk = [];
function churn(n = 60) { let last; for (let i = 0; i < n; i++) { last = { i, s: 'x' + i, a: [i, i + 1] }; junk[i & 63] = last; } return last; }
const log = (...a) => console.log(...a);
const list = [], some = [];
const fill = (n, f) => { for (let i = 0; i < n; i++) { list.push(f(i)); some.push(i); } churn(); };

// ---- the receiver of a getter
class P { constructor(k) { this.v = 'p' + k; } get g() { churn(8); return this.v + this.v.length; } }
class Q extends P { get g() { churn(8); return super.g + this.v; } }
const own = (k) => Object.defineProperty({ v: 'own' + k }, 'g', { configurable: true, enumerable: true, get() { delete this.g; churn(8); return this.v; } });
const access = function (key) { return this[key]; };
const inner = (k) => ({ v: 'in' + k, get q() { churn(8); return this.v + 'q'; } });
const bound = (k) => Object.defineProperty({ n: k }, 'g', { get: access.bind(inner(k), 'q') });
const fun = (k) => Object.defineProperty(() => k, 'g', { get() { churn(8); return 'fun' + this(); } });
const arr = (k) => Object.defineProperty([k, k + 1], 'g', { get() { churn(8); return 'arr' + this.join(); } });
const under = (k) => Object.create({ get g() { churn(8); return 'under' + this.w; } }, { w: { value: k } });
const kinds = [(k) => new P(k), (k) => new Q(k), own, bound, fun, arr, under];
const byName = (l) => l.pop().g, byKey = (l, key) => l.pop()[key], both = (l) => { const x = l.pop().g; return x + l.pop().g; };
for (const f of kinds) { fill(24, f); let s = ''; for (let i = 0; i < 8; i++) s += byName(list) + ',' + byKey(list, 'g') + ' '; for (let i = 0; i < 4; i++) s += both(list) + ' '; log(1, s, list.length); }
fill(28, (k) => kinds[k % 7](k)); { let s = ''; while (list.length) s += byName(list) + ' '; log(2, s); }

// ---- what `yield*` and `for await` go over
const source = (k, give) => { const it = { v: 'it' + k, n: 0, next() { churn(8); return give({ value: this.v + this.n++, done: this.n > 3 }); } }; for (const m of ['return', 'throw']) Object.defineProperty(it, m, { get() { churn(8); return function (x) { churn(8); return give({ value: x.v + this.v, done: true }); }; } }); return it; };
const plain = (x) => x, later = (x) => Promise.resolve(x);
const late = (k) => ({ k: { v: k }, get [Symbol.asyncIterator]() { churn(8); return undefined; }, get [Symbol.iterator]() { churn(8); const o = this.k; return () => source('s' + o.v, plain); } });
const soon = (k) => ({ k: { v: k }, get [Symbol.asyncIterator]() { churn(8); return function () { churn(8); return source('a' + this.k.v, later); }; }, get [Symbol.iterator]() { churn(8); return function () { churn(8); return source('t' + this.k.v, plain); }; } });
const none = (k) => ({ k, get [Symbol.asyncIterator]() { churn(8); return null; }, get [Symbol.iterator]() { churn(8); return undefined; } });
const sorted = (k) => ({ length: 2, 0: { toString() { churn(8); return 'b' + k; } }, 1: { toString() { churn(8); return 'a' + k; } }, n: 0, next() { return { value: String(this[this.n++]), done: this.n > 2 }; }, get [Symbol.iterator]() { churn(8); return Array.prototype.sort; } });      // what is built in needs `this` until its end
function* goes(l) { return yield* l.pop(); }
async function* asks(l) { return yield* l.pop(); }
async function all(l) { let s = ''; for await (const x of l.pop()) s += x; return s; }
async function one(l) { for await (const x of l.pop()) return x; }
const name = (f) => { try { return f(); } catch (e) { return e.name; } };
for (const f of [late, soon, none, sorted]) { fill(6, f); let s = ''; for (let i = 0; i < 6; i++) s += name(() => [...goes(list)].join()) + ' '; log(3, s); }
// what is sent through
for (const m of ['return', 'throw']) { let s = ''; for (let i = 0; i < 6; i++) { fill(1, soon); const g = goes(list); s += g.next().value; fill(1, (k) => ({ v: 'sent' + i })); s += g[m](list.pop()).value + ' '; } log(4, s); }
(async () => {
  for (const f of [late, soon, none, sorted]) for (const how of [all, one]) { fill(4, f); let s = ''; for (let i = 0; i < 4; i++) try { s += await how(list) + ' '; } catch (e) { s += e.name + ' '; } log(5, s); }
  for (const f of [late, soon]) for (const m of ['return', 'throw']) { let s = ''; for (let i = 0; i < 4; i++) { fill(1, f); const g = asks(list); s += (await g.next()).value; fill(1, (k) => ({ v: 'sent' + i })); const p = g[m](list.pop()); churn(); s += (await p).value + ' '; } log(6, s); }
})();
