// A place where training only ever saw arrays or texts can get an object that holds all sorts of things, and one of those
// is the very same built-in method. It has to be called on that object.
const show = (...a) => console.log(...a.map((x) => typeof x === "string" ? x : JSON.stringify(x)));
function options(l) { const o = {}; for (const [k, v] of l) o[k] = v; return o; }
class Box { constructor(rows) { this.rows = rows; this.name = "box"; } }
function cut(b) { return b.rows.slice(1); }
function glue(b) { return b.rows.join("-"); }
function each(b) { return b.rows.map((x) => x + 1); }
function code(b, i) { return b.rows.charCodeAt(i); }
function has(b, k) { return b.rows.hasOwnProperty(k); }
function size(b) { let n = 0; for (const k in b.rows) n++; return n; }
const lent = () => ({ length: 2, 0: 7, 1: 8, slice: Array.prototype.slice, join: Array.prototype.join });
const own = () => ({ size: 2, slice: Array.prototype.slice, map: 5 });
const all = [["a", 1], ["b", "two"], ["c", [3]], ["d", true], ["e", null]];
class Bag { constructor(...a) { this.length = a.length; this.top = a[0]; for (let i = 0; i < a.length; i++) this[i] = a[i]; } }
Bag.prototype.slice = Array.prototype.slice;
Bag.prototype.join = Array.prototype.join;
class Sack extends Bag { get map() { return Array.prototype.map; } }
let sum = 0;
for (let i = 0; i < 400; i++) {
  const l = new Box([i, i + 1, i + 2]), t = new Box("text " + i), o = new Box(options(all));
  sum += cut(l).length + glue(l).length + each(l)[0] + code(t, 1) + size(o) + (has(o, "a") ? 1 : 0) + (has(o, "slice") ? 1 : 0);
}
for (let i = 0; i < 50; i++) { sum += size(new Box(new Bag(i, 2))) + size(new Box(new Sack(i, 3))) + size(new Box(lent())) + size(new Box(own())); }
show(sum);
