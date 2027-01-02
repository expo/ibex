// Classes that use their own name inside, once and many times.
var A = class a { n = 1; clone() { let e = new a; return e.n = this.n + 1, e } static make() { return new a } is(x) { return x instanceof a } get me() { return a } };
let s = 0; for (let i = 0; i < 2000; i++) { let x = A.make(); x = x.clone().clone(); s += x.n + x.is(x) + (x.me === A) } console.log(s, typeof a, A.name);
var B = class b extends A { static count = 0; static next() { return ++b.count } clone() { b.count += 10; return super.clone() } };
for (let i = 0; i < 100; i++) B.next(); console.log(B.count, new B().clone() instanceof B, new B().clone() instanceof A, B.count);
// Its name cannot be set from inside, and is not there while the class is being made.
var C = class c { set() { try { c = 1 } catch (e) { return e.constructor.name + ": " + e.message } } }; console.log(new C().set());
try { var D = class d { static x = d.name; static [d.name] = 1 } } catch (e) { console.log(e.constructor.name + ": " + e.message) }
try { var D2 = class d2 extends (() => d2)() {} } catch (e) { console.log(e.constructor.name + ": " + e.message) }
var E = class e1 { static x = e1.name + "!"; static f = () => e1; static { this.y = e1 === this } }; console.log(E.x, E.f() === E, E.y);
// In a loop, a function and a field there is a class for each time.
const l = []; for (let i = 0; i < 4; i++) l.push(class k { static i = i; get() { return k.i * 10 } same(o) { return o instanceof k } });
console.log(l.map(k => new k().get()).join(), new l[0]().same(new l[1]), new l[2]().same(new l[2]));
function make(v) { return class k { get() { return k.v } static v = v } } const m = [make(1), make("x")]; console.log(m.map(k => new k().get()).join(), m[0] === m[1]);
class F { inner = class g { get() { return g } } } const f1 = new F, f2 = new F; console.log(f1.inner === f2.inner, new f1.inner().get() === f1.inner, new f2.inner().get() === f1.inner);
let w = 0; do { l.push(class q { static w = w; get() { return q.w } }) } while (++w < 3); while (w-- > 0) l.push(class q { static w = w; get() { return q.w } });
console.log(l.slice(4).map(k => new k().get()).join());
// A name like one outside of it, and one only under a condition.
var g = 5, G = class g { get() { return typeof g } }; console.log(new G().get(), g); if (g > 3) { var H = class h { get() { return h.name } }; console.log(new H().get()) }
A = null; console.log(new B().clone().n, new B().clone().is(new B));
const t = new Uint32Array(8); class T { t = t; at(i) { return this.t[i] + this.t.length } put(i, v) { this.t[i] = v } } const u = new T; for (let i = 0; i < 1000; i++) u.put(i & 7, i * 5e6); console.log(u.at(3), u.at(7), u.t.length);
