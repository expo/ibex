// Objects and classes: missing and deleted properties, inheritance, accessors, methods on several classes.
class Shape { constructor(name) { this.name = name; this.tag = 0; } area() { return 0; } label() { return this.name + ":" + this.area(); } get twice() { return this.area() * 2; } set twice(v) { this.tag = v; } static make(n) { return new Shape(n); } }
class Circle extends Shape { constructor(r) { super("circle"); this.r = r; } area() { return Math.round(3 * this.r * this.r); } }
class Box extends Shape { constructor(w, h) { super("box"); this.w = w; this.h = h; } area() { return this.w * this.h; } label() { return "[" + super.label() + "]"; } }
class Cube extends Box { constructor(w) { super(w, w); this.depth = w; } area() { return this.w * this.h * 6; } }
const shapes = [new Circle(2), new Box(2, 3.5), new Cube(2), Shape.make("none")];
for (const s of shapes) { s.twice = s.area() + 1; console.log(s.label(), s.twice, s.tag, s instanceof Box, s instanceof Shape, s instanceof Circle, s instanceof Cube); }
class Counter { count = 0; #hidden = 5; step; bump() { this.count++; this.#hidden += 2; return this.#hidden; } static total = 10; static add(n) { Counter.total += n; return Counter.total; } }
const c = new Counter(); console.log(c.bump(), c.bump(), c.count, c.step, Counter.add(5), Counter.total); c.step = "x"; console.log(c.step);
const o = { a: 1, b: "two", c: null, d: undefined, e: true, f: [1, 2], g: { h: 1.5 } };
console.log(JSON.stringify(o), JSON.stringify([]), JSON.stringify({}), JSON.stringify([undefined, NaN, -0, 1e21, "q\"\\\n\u0001é"]), JSON.stringify("x"), JSON.stringify([[1, [2, [3]]]]));
console.log(o.a, o.zzz, o.c, o.d === undefined, o.g.h); o.a = 5; o.zzz = 9; console.log(o.a, o.zzz); delete o.zzz; console.log(o.zzz); o.zzz = "back"; console.log(o.zzz, JSON.stringify(o));
function maybe(k) { const r = { k }; if (k > 1) r.extra = k * 1.5; if (k > 2) r.word = "w" + k; return r; }
for (let i = 0; i < 4; i++) { const m = maybe(i); console.log(m.k, m.extra, m.word, m.extra === undefined, m.word ? "yes" : "no", m.extra ?? -1); }
function first(list) { return list.length ? list[0] : null; }
console.log(first([])?.x, first([{ x: 3 }])?.x, first([{ x: { y: 4 } }])?.x?.y, o?.g?.h, first([])?.x ?? "none");
class Node2 { constructor(v) { this.v = v; this.next = null; } } let head = null; for (let i = 0; i < 5; i++) { const n = new Node2(i); n.next = head; head = n; } let out = ""; for (let n = head; n; n = n.next) out += n.v; console.log(out);
class Tree { constructor() { this.root = null; this.size = 0; } add(k) { const n = { k, l: null, r: null }; this.size++; if (!this.root) { this.root = n; return this; } let p = this.root; for (;;) { if (k < p.k) { if (!p.l) { p.l = n; return this; } p = p.l; } else { if (!p.r) { p.r = n; return this; } p = p.r; } } } walk(f, n = this.root) { if (n) { this.walk(f, n.l); f(n.k); this.walk(f, n.r); } } }
const t = new Tree(); [5, 2, 8, 1, 9, 3].forEach((k) => t.add(k)); let w = ""; t.walk((k) => { w += k + " "; }); console.log(w, t.size);
const { a: aa, g: { h }, missing = "dflt", f: [f0, , f2 = 7] } = o; console.log(aa, h, missing, f0, f2);
function opts({ x = 1, y = 2 } = {}, [p, q] = [3, 4], ...rest) { return [x, y, p, q, rest.length].join(); } console.log(opts(), opts({ x: 5 }, [6, 8]), opts({ y: 0 }, [1, 2], 3, 4));
const obj2 = { n: 1, inc() { return ++this.n; } }; console.log(obj2.inc(), obj2.inc(), obj2.n, obj2["n"]);
// A property that is undefined is still there.
const perhaps = {};
if (Date.now() > 5) perhaps.x = undefined;
console.log(Object.keys(perhaps).join(), Object.hasOwn(perhaps, "x"), Object.hasOwn(perhaps, "y"), JSON.stringify(perhaps));
