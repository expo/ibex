// What compiled code throws itself says the same as in the interpreter, in the same line, and can be caught.
const kinds = [{ a: 1, f: (x) => x + 1, list: [1, 2] }, { a: 2, f: (x) => x + 2, list: [3] }];
const find = (n) => kinds.find((k) => k.a === n);
const first = (n) => (n > 2 ? undefined : n > 1 ? null : { p: { q: n }, list: [n] });
function get(n) { return find(n).a }
function deep(n) { return first(n).p.q }
function index(n, i) { return first(n).list[i] }
function at(n, i) { const l = n ? [[1], [2]] : undefined; return l[i] }
function set(n) { const o = first(n); o.p = { q: 5 }; return o.p.q }
function put(n, i) { const l = n ? [1, 2] : null; l[i] = 7; return l.length }
function call(n) { const f = n ? (x) => x * 2 : undefined; return f(4) }
function method(o, n) { return o.f(n) }
function keys(n) { return Object.keys(first(n)).join() }
function sum(l) { return l.reduce((a, b) => a + b) }
function tryIt(name, f) { try { return name + " " + f() } catch (e) { return name + " " + (e instanceof TypeError) + " " + e.message } }
const all = [
  () => tryIt("get", () => get(1)), () => tryIt("get", () => get(9)), () => tryIt("deep", () => deep(1)), () => tryIt("deep", () => deep(2)), () => tryIt("deep", () => deep(3)),
  () => tryIt("index", () => index(1, 0)), () => tryIt("index", () => index(2, 0)), () => tryIt("at", () => at(1, 1)[0]), () => tryIt("at", () => at(0, 1)),
  () => tryIt("set", () => set(1)), () => tryIt("set", () => set(3)), () => tryIt("put", () => put(1, 1)), () => tryIt("put", () => put(0, 1)),
  () => tryIt("call", () => call(1)), () => tryIt("method", () => method(kinds[0], 3)), () => tryIt("keys", () => keys(1)), () => tryIt("keys", () => keys(3)),
  () => tryIt("sum", () => sum([1, 2, 3])), () => tryIt("sum", () => sum([])),
];
for (const f of all) console.log(f());
let n = 0;
for (let i = 0; i < 5; i++) { try { n += get(i) } catch { n += 100 } finally { n += 1000 } }
console.log(n);
console.log([1, 2].map((x) => get(x)), get(2));
