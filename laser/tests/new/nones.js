// Integers that can be null or undefined, in fields, variables, arguments, closures, statics and arrays, and what becomes of them.
const out = [];
class Node { constructor(id) { this.id = id; this.prev = null; this.next = undefined; this.count = 0; } link(p, n) { this.prev = p; this.next = n; return this; } }
const list = []; for (let i = 0; i < 12; i++) list.push(new Node(i));
for (let i = 0; i < 12; i++) list[i].link(i > 0 ? i - 1 : null, i < 11 ? i + 1 : undefined);
const walk = (at) => { let n = 0, s = ""; while (at != null) { s += list[at].id + ","; at = list[at].next; n++; } return s + n; };
const back = (at) => { let s = ""; while (at !== null) { s += at + "<"; at = list[at].prev; } return s; };
out.push(walk(0), walk(7), back(11), back(0));
const first = (a, p) => { for (let i = 0; i < a.length; i++) if (p(a[i])) return i; return null; };
const firstU = (a, p) => { for (let i = 0; i < a.length; i++) if (p(a[i])) return i; };
for (const k of [0, 3, 11, 12, -1]) { const a = first(list, n => n.id === k), b = firstU(list, n => n.id === k); out.push([a, b, a === null, b === undefined, a == null, b == null, !a, !b, a + 1, b + 1, a | 0, b | 0, -a, String(a), `${b}`, a === b, a == b, a >= 0, b >= 0, a < 5, b < 5, typeof a, typeof b, a ?? "none", b ?? "none", a || "no", b || "no", JSON.stringify({ a, b }), Number.isInteger(a), isNaN(a), isNaN(b)].join(" ")); }
let best = null, last; const seen = [5, 3, 8, 3, 1, 9]; for (let i = 0; i < seen.length; i++) { if (best === null || seen[i] < seen[best]) best = i; if (seen[i] === 3) last = i; } out.push(best, last);
let g = null; const setG = x => { g = x; }, getG = () => g; out.push(getG()); setG(4); out.push(getG(), getG() * 2); setG(null); out.push(getG(), getG() * 2); setG(0); out.push(getG(), Object.is(getG(), 0));
class S { static cur = null; static und; static step(n) { S.und = S.cur; S.cur = n; return S.und; } } out.push(S.und, S.cur, S.step(1), S.step(2), S.step(null), S.cur, S.und, S.step(3), S.und);
const counter = () => { let c = null; return { inc() { c = c === null ? 0 : c + 1; return c; }, get() { return c; }, off() { c = null; } }; }; const c1 = counter(); out.push(c1.get(), c1.inc(), c1.inc(), c1.get()); c1.off(); out.push(c1.get(), c1.inc());
const o = { a: 1, b: null, c: undefined, d: 7 }; const vals = Object.values(o); out.push(JSON.stringify(vals), JSON.stringify(o), Object.entries(o).join("|")); o.b = 5; o.c = 6; out.push(JSON.stringify(o), JSON.stringify({ ...o, a: null }));
const lim = [2147483647, -2147483647, -2147483648, 2147483648, -0, 1.5, NaN, 0]; class Box { constructor(v) { this.v = v; } } const bx = new Box(null); for (const v of [1, null, 2, 3, null]) { bx.v = v; out.push(bx.v); } for (const v of lim) { bx.v = v; out.push(Object.is(bx.v, v), 1 / bx.v); } bx.v = "text"; out.push(bx.v); bx.v = undefined; out.push(bx.v, "v" in bx);
class Opt { constructor(x) { if (x !== undefined) this.x = x; this.y = 1; } } out.push(JSON.stringify(new Opt(3)), JSON.stringify(new Opt()), "x" in new Opt(), new Opt().x, Object.keys(new Opt(2)).join());
const arr = [null, 1, 2, null]; out.push(arr.indexOf(null), arr.filter(x => x !== null).join(), arr.map(x => x === null ? -1 : x).join(), arr.reduce((a, x) => a + x, 0)); const mp = new Map([[null, 1], [1, null], [2, 3]]); out.push(mp.get(null), mp.get(1), mp.get(5), [...mp.values()].join());
const pick = (a, i) => { const x = i < a.length ? a[i] : undefined; return x === undefined ? "end" : x + 1; }; out.push(pick([1, 2], 0), pick([1, 2], 1), pick([1, 2], 2)); const swap = (p) => { const [x = 9, y = 8] = p; return x * 10 + y; }; out.push(swap([1, 2]), swap([undefined, 2]), swap([]));
function fib(n, m = null) { if (m !== null && n < m) return m; return n < 2 ? n : fib(n - 1, m) + fib(n - 2, m); } out.push(fib(12), fib(12, 3));
const sw = x => { switch (x) { case null: return "null"; case undefined: return "undef"; case 0: return "zero"; case 1: return "one"; default: return "many"; } }; out.push([null, undefined, 0, 1, 2].map(sw).join()); out.push(sw(first(list, n => n.id === 1)), sw(first(list, n => n.id === 99)), sw(firstU(list, n => n.id === 99)));
try { null.x; } catch (e) { out.push(e instanceof TypeError); } const nn = first(list, n => n.id === 99); try { out.push(nn.toFixed(2)); } catch (e) { out.push(e instanceof TypeError); } out.push(first(list, n => n.id === 4).toFixed(2), list[first(list, n => n.id === 5)].id, list[firstU(list, n => n.id === 50)], seen[first(list, n => n.id === 2)]);
let m = { t: null }; for (let i = 0; i < 50; i++) { const t = m.t; m = { t: i % 7 === 0 ? null : t === null ? i : t + 1 }; } out.push(m.t); function* gen() { let l = null; for (let i = 0; i < 4; i++) { l = (yield l) ?? i; } return l; } const it = gen(); out.push(JSON.stringify([it.next(), it.next(5), it.next(), it.next(0), it.next()]));
(async () => { let r = null; for (const k of [1, 99]) { r = await first(list, n => n.id === k); out.push(r); } console.log(out.map(String).join("\n")); })();
