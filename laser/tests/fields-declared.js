// Fields that a class declares without a value and that its constructor sets: whether anything sees them before that.
const log = [];
class Plain { a; b; n; constructor(x) { this.a = x; this.n = 0; this.b = x + 1; } add() { this.n += this.a; return this.n; } }
class Late { a; b; constructor(x) { this.a = x; if (x > 2) this.b = x; } }
class Reads { a; b; constructor(x) { this.b = this.a === undefined ? 1 : 2; this.a = x; } }
class Shows { a; b; constructor(x) { log.push(Object.keys(this).join(), JSON.stringify(this)); this.a = x; this.b = x; } }
class Calls { a; n; constructor(x) { this.look(); this.a = x; this.n = x; } look() { log.push(String(this.a) + this.n); } }
class Leaks { self; constructor() { Leaks.last = this; } }
class Child extends Leaks { a; k; constructor(f) { super(); f(); this.a = 5; this.k = 6; } }
class Getter { a; b; constructor(o) { this.b = o.v; this.a = 7; } }
class Throws { a; b; constructor(o) { this.a = 1; Throws.keep = () => this.b; if (o) throw new Error("no"); this.b = 2; } }
class Order { a; b; c; constructor() { this.c = 1; this.a = 2; this.b = 3; } }
class Never { a; b; constructor() { this.a = 1; } }
class Loop { n; constructor(l) { for (const x of l) this.n = x; } }
class Sets { a; b; constructor(x) { this.b = 1; this.v = x; this.a = 2; } set v(x) { log.push("v" + this.a + x); } }
class Text { s; o; l; constructor(s) { this.s = s; this.o = { s }; this.l = [s]; } }
class Early { a; constructor(x) { if (x) return; this.a = 1; } }
let sum = 0;
for (let i = 0; i < 50; i++) { const p = new Plain(i); p.add(); p.add(); sum += p.n + p.b; const t = new Text("x" + i); sum += t.s.length + t.o.s.length + t.l.length; }
console.log(sum, JSON.stringify([new Plain(1), new Late(1), new Late(3), new Reads(1), new Order(), new Never(), new Loop([]), new Loop([1, 2]), new Text("q"), new Early(1), new Early(0)]));
console.log(Object.keys(new Order()).join(), "b" in new Never(), new Never().b, "n" in new Loop([]), Object.keys(new Early(1)).join());
new Shows(1); new Calls(2); new Child(() => log.push(String(Leaks.last.a) + ("a" in Leaks.last) + Object.keys(Leaks.last).join()));
new Getter({ get v() { log.push("got"); return 1; } }); new Sets(4);
try { new Throws(1); } catch (e) { log.push(e.message + Throws.keep()); } new Throws(0); log.push(Throws.keep());
const p = new Plain(2); p.n = 1.5; log.push(p.add()); p.n = "t"; log.push(p.add()); p.n = undefined; log.push(p.add()); delete p.n; log.push(p.add(), Object.keys(p).join()); p.a = null; log.push(p.add());
console.log(log.join("|"));
