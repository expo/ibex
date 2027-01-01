// Calls whose results nobody looks at, whatever they give, and arguments that the analysis does not foresee.
class A { constructor(n) { this.n = n; } go(k) { return k % 3 ? this : null; } }
class B { constructor(n) { this.n = n; } go(k) { return k % 5 ? { b: k } : undefined; } }
let sum = 0;
function root(node, k) { sum = (sum * 7 + node.n + k) | 0; return k % 11 === 0 ? node : k % 7 === 0 ? null : k % 5 === 0 ? undefined : k % 3 === 0 ? "text" + k : k % 2 ? k : [k]; }
function run(list, n) { for (let i = 0; i < n; i++) { const x = list[i % list.length]; i !== 3 && root(x, i); x.go(i); i % 4 || x.go(i + 1); } }
const list = [new A(1), new B(2), new A(3)];
for (let i = 0; i < 50; i++) run(list, 40);
console.log(sum);
function fails(k) { if (k === 77) throw new Error("at " + k); return k & 1 ? { k } : k; }
let caught = 0;
for (let i = 0; i < 200; i++) { try { fails(i % 100); caught += 2; } catch (e) { caught = caught * 3 + e.message.length | 0; } }
console.log(caught);
// Through JSON and through a dictionary, where the analysis loses sight of it.
const props = JSON.parse('{"a":[{"v":1},{"v":2},{"v":3}],"b":"abc"}'); const own = []; for (let i = 0; i < 20; i++) own.push({ v: i, w: "w" + i });
props["d" + "ata"] = own;
const item = (items, i) => items[i], count = (items) => items.length;
function use(p, name, get, len) { let t = 0; const l = p[name]; for (let i = -1; i <= len(l); i++) { const x = get(l, i); t += x === undefined ? 1000 : x.v; } return t; }
let r = 0; for (let i = 0; i < 100; i++) r = (r * 3 + use(props, i % 3 ? "data" : "a", item, count)) | 0;
console.log(r, item("xyz", 1), item([5], 0), count("four"), item({ k: 9 }, "k"));
