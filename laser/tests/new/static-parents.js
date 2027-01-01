// Static properties that classes have from their parents, also when those come late or by a name that is not written there.
let s = ""; const mix = (c, o) => { for (const k in o) c[k] = o[k]; return c; }, get = (c, k) => c[k];
{ class Base {} class Mid extends Base { static own = 1; } class Leaf extends Mid {}
  Base.early = "e"; for (let i = 0; i < 10; i++) { s += Leaf.early + Leaf.own + Mid.early + get(Leaf, "own") + " "; if (i === 5) { Mid.own = 2; Base.early = "E"; } if (i === 7) Leaf.own = 3; if (i === 8) delete Leaf.own; }
  console.log(s); mix(Base, { late: 5, early: 6 }); s = ""; for (let i = 0; i < 10; i++) { s += Leaf.late + "" + Leaf.early + Mid.late + " "; if (i === 4) mix(Mid, { late: 7 }); } console.log(s, Object.keys(Leaf), Object.keys(Mid)); }
s = ""; function Old() {} Old.first = "f"; Old.make = function () { return new this(); }; mix(Old, { mixed: 1 });
class Kid extends Old { static mine = 1; static read() { return this.first + this.mixed + this.mine; } } class Grand extends Kid { static read() { return super.read() + super.mine; } }
for (let i = 0; i < 6; i++) s += [Kid.first, Kid.mixed, Grand.mine, Kid.read(), Grand.read(), Kid.make() instanceof Kid, Grand.make().constructor === Grand].join() + ";";
console.log(s); s = "";
class A { static f() { return "method"; } } class B extends A { static f = () => "field"; } class C extends B { static g() { return super.f(); } } for (let i = 0; i < 3; i++) s += C.f() + B.f() + A.f() + C.g(); const { f, first } = { ...C, first: Grand.first }; s += (f === undefined) + first; console.log(s);
class P { static count = 0; static n = [1]; static add() { this.count++; Q.count += 2; return this.count; } } class Q extends P {} for (let i = 0; i < 5; i++) s = Q.add() + "," + P.add() + "," + P.count + Q.count + Object.keys(Q) + (Q.n === P.n); console.log(s);
// A parent that changes before and after its subclass is made, and one of many siblings.
function late(when) { class Up { static a = 1; who() { return "up"; } } if (when) mix(Up, { b: 2 }); class Down extends Up { static c = 3; who() { return "down" + super.who(); } } if (!when) mix(Up, { b: 4 }); const d = new Down(); return [Down.a, Down.b, Down.c, d.who(), d instanceof Up, d.constructor === Down, Object.getPrototypeOf(Down) === Up, Down.name].join(); }
console.log(late(true), late(false), late(true));
function Component(p) { this.props = p; } Component.prototype.isReactComponent = {};
class List extends Component { size() { return 2; } } class Plain extends Component { size() { return 1; } }
const all = [new List(1), new Plain(1)]; let last = ""; const look = (c) => c.constructor.nothing + "/" + c.size() + (c instanceof Component);
for (let r = 0; r < 40; r++) { const t = all.map(look).join(";"); if (r === 10) List.nothing = "own"; if (r === 20) Component.nothing = "above"; if (r === 30) Object.defineProperty(Component, "nothing", { get() { return "got" + this.name; } }); if (t !== last) console.log(r, last = t); if (r === 5) all.push(new List(3), new Plain(4)); }
class Registry { static items = new Map(); static register(k, v) { this.items.set(k, v); return this; } static size() { return this.items.size; } } class Sub1 extends Registry {} class Sub2 extends Registry { static items = new Map(); }
for (let i = 0; i < 20; i++) { Sub1.register("a" + i, i); Sub2.register("b", i); Registry.register("c", i); } console.log(Registry.size(), Sub1.size(), Sub2.size(), Sub1.items === Registry.items);
