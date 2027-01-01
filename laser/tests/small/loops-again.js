// Loops where something unexpected comes up now and then: the interpreter has to be able to leave them again.
function sum(l) { let s = 0, n = 0; for (let i = 0; i < l.length; i++) { const x = l[i]; if (typeof x === "string") { n++; continue } s += x.v; if (x.w) s += x.w.length } return s + ":" + n }
const l = [];
for (let i = 0; i < 3000; i++) l.push(i % 701 === 700 ? "s" + i : i % 97 === 5 ? { v: i, w: "ab", z: 1 } : { v: i });
console.log(sum(l), sum(l.slice(0, 50)));
// Out of two loops at once, with what was found.
function find(rows, want) { for (let i = 0; i < rows.length; i++) { for (let j = 0; j < rows[i].length; j++) { const x = rows[i][j]; if (x.id === want) return [i, j, x]; } } return null }
const rows = [];
for (let i = 0; i < 40; i++) { const r = []; for (let j = 0; j < 50; j++) r.push((i * j) % 37 === 36 ? { id: "t" + i * j, late: true } : { id: i * 100 + j }); rows.push(r) }
console.log(find(rows, 3949), find(rows, "t72"), find(rows, -1));
// Exceptions in the middle, caught in the loop, around it, and not here.
function risky(l, f) { let good = 0, bad = []; for (const x of l) { try { good += f(x) } catch (e) { bad.push(e.message + good); if (bad.length > 5) throw new Error("too many: " + bad.join()) } } return good + bad.join() }
const f = x => { if (typeof x === "string" && x.length > 3) throw new Error(x); return typeof x === "string" ? 1 : x.v };
console.log(risky(l.slice(0, 2200), f));
try { console.log(risky(l.concat(l), f)) } catch (e) { console.log(e.message) }
function around(l) { let i = 0; try { for (; i < l.length; i++) l[i].v.toFixed(0) } catch (e) { return i + e.name } finally { i = -1 } return "all " + i }
console.log(around(l), around(l.slice(0, 700)));
// Values that change their type on the way, minus zero, closures over loop variables, and text that grows.
function mix(n) { let a = 0, t = "", fs = []; for (let i = 0; i < n; i++) { if (i % 500 === 499) a = a + "x"; if (typeof a === "string" && i % 500 === 3) a = a.length; a = typeof a === "number" ? -a * (i % 3) : a; t += i % 10; if (i % 400 === 0) fs.push(() => i + t.length) } return [Object.is(a, -0), a, t.length, fs.map(f => f())] }
console.log(mix(2000), mix(2003), mix(5));
class List { items = []; #n = 0; add(x) { this.items.push(x); this.#n++; return this } total() { let t = 0; for (const x of this.items) { if (x === null) { this.#n--; continue } t += x.v ?? x } return t + this.#n } }
const b = new List; for (let i = 0; i < 2500; i++) b.add(i % 611 === 610 ? null : i % 300 === 7 ? { v: 1, q: [] } : i % 299 === 7 ? "7" : i % 2 ? i : { v: i });
{ const t = b.total(), u = b.total(); let h = 0; for (const c of t) h = (h * 31 + c.charCodeAt(0)) % 1000003; console.log(t.length, h, u.length, u.slice(0, 30), u.slice(-30)) }
let depth = 0; function deep(l, d) { let s = 0; for (const x of l) { s++; if (Array.isArray(x)) s += deep(x, d + 1); else if (x === "odd") depth = Math.max(depth, d) } return s }
let nest = ["odd"]; for (let i = 0; i < 60; i++) nest = i % 2 ? [1, nest, "odd", { v: 2 }] : [nest, i];
console.log(deep(nest, 0), depth); { let s = 0; for (let k = 0; k < 40; k++) s += deep(nest, 0); console.log(s) }
do { depth -= 3; if (depth % 7 === 0) l.length = 10 } while (depth > 0);
console.log(depth, sum(l));
