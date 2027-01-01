// Functions that a program uses as classes, as written before there was `class`: with `new`, as a parent, called for another object, and with a prototype that changes.
const log = (...a) => console.log(...a.map((x) => typeof x === 'string' ? x : JSON.stringify(x)));
const tried = (f) => { try { return f(); } catch (e) { return e.name; } };
function Point(x, y) { this.x = x; this.y = y; }
Point.prototype.len = function () { return this.x * this.x + this.y * this.y; };
Point.prototype.add = function (o) { return new Point(this.x + o.x, this.y + o.y); };
Object.defineProperty(Point.prototype, 'sum', { get() { return this.x + this.y; }, configurable: true });
function Point3(x, y, z) { Point.call(this, x, y); this.z = z; }
Point3.prototype = Object.create(Point.prototype); Point3.prototype.constructor = Point3;
Point3.prototype.len = function () { return Point.prototype.len.call(this) + this.z * this.z; };
function work(n) { let p = new Point(0, 0), s = 0; for (let i = 0; i < n; i++) { p = p.add(new Point(i, 1)); s += new Point3(i, 2, 3).len() + p.sum; } return s + p.len(); }
log(work(1000));
// a class that extends one of them, with and without a constructor of its own, and another `new.target`
class Named extends Point { constructor(name, ...a) { super(...a); this.name = name; } len() { return super.len() + this.name.length; } }
class Plain extends Point { }
class Below extends Named { constructor() { super('below', 1, 2); this.also = super.sum; } }
function Other() { } Other.prototype.other = true;
for (let i = 0; i < 3; i++) {
  log(new Named('n', 1, 2), new Named('n', 1, 2).len(), new Plain(3, 4).len(), new Plain(3).y === undefined, new Below(), new Below() instanceof Point);
  const o = Reflect.construct(Point, [5, 6], Other); log(o, o.other, o.len === undefined, o instanceof Point, Reflect.construct(Point3, [1, 2, 3], Other).z);
}
log(tried(() => Point(1, 2)), new (Point.bind(null, 7))(8), [1, 2].map((x) => new Point(x, x)).length);
// what they give in place of the object
function Gives(x) { this.own = 1; if (x) return x; } class G2 extends Gives { constructor(x) { super(x); this.behind = 1; } }
for (const x of [undefined, 1, 'text', { given: 1 }, [1]]) log(new Gives(x), new G2(x), x && typeof x === 'object' && new Gives(x) === x);
// one function with many prototypes, and the forms that it gives its objects
function Many(i) { this.i = i; if (i % 3) this['p' + i % 5] = i; }
const made = []; for (let i = 0; i < 40; i++) { Many.prototype = { which: i, get twice() { return this.i * 2; } }; for (let j = 0; j < 4; j++) made.push(new Many(i + j)); }
log(made.reduce((s, m) => (s * 31 + m.which * m.twice + Object.keys(m).length) | 0, 0), made[7], made[159].which);
const news = Array.from({ length: 24 }, (_, i) => { const f = function () { }; f.prototype = { n: i }; return f; }); log(news.map((f) => { const m = Reflect.construct(Many, [4], f); return m.n * 10 + m.i; }));
Many.prototype = 5; log(Object.getPrototypeOf(new Many(1)) === Object.prototype);
// `new.target` that has its prototype from a getter or from a proxy, and one where that throws
const asked = []; const nt = new Proxy(function () { }, { get(t, k) { asked.push(String(k)); if (asked.length === 3) throw new RangeError('no'); return { from: asked.length }; } });
for (const F of [Point, Named, Many, Array, Date]) log(F.name, tried(() => { const o = Reflect.construct(F, [2020, 1], nt); return Object.getPrototypeOf(o); }), asked);
// a prototype with a setter for what the constructor sets, and one that lets nobody set it
function Sets(v) { this.v = v; this.w = v; } Object.defineProperty(Sets.prototype, 'v', { set(x) { this.seen = 'set ' + x; } }); log(new Sets(1)); Object.defineProperty(Sets.prototype, 'w', { value: 1, writable: false }); log(tried(() => { 'use strict'; return new Sets(2); }));
// the prototype of a class that is known gets more while objects are there, and one of its methods goes
const p = new Point(3, 4), q = new Point3(1, 1, 1); Point.prototype.more = () => 'more'; log(p.more(), q.more()); delete Point.prototype.sum; log(p.sum === undefined, q.sum === undefined); Point.prototype.len = () => 'len'; log(p.len(), q.len(), work(3));
Object.setPrototypeOf(Point3.prototype, { len() { return 1; }, sum: 5 }); log(q.sum, tried(() => q.add(p)), q instanceof Point, new Point3(1, 2, 3));
