// Functions that are used as classes, with everything that a prototype can have: what a training run says about them in `proto`
const sym = Symbol("own"), other = Symbol();
function Full(x) { this.x = x; }
Full.prototype.$m1 = function () { return this.x + 1; };
Full.prototype._n = 1.5; Full.prototype.big = 1e300; Full.prototype.neg = -0; Full.prototype.yes = true; Full.prototype.no = false; Full.prototype.none = undefined; Full.prototype.nil = null;
Full.prototype.text = "text"; Full.prototype.list = [1, 2]; Full.prototype.native = Math.max; Full.prototype[sym] = 7; Full.prototype[other] = 8;
Object.defineProperty(Full.prototype, "got", { get() { return this.x * 2; }, enumerable: true, configurable: true });
Full.prototype.gone = 1; delete Full.prototype.gone;
const seen = new Full(4); Full.prototype.late = function () { return "late " + this.x; }; Full.prototype._n = 2.5;
Full.prototype.after = 1; delete Full.prototype.after;
console.log(seen.$m1(), seen._n, seen.big, Object.is(seen.neg, -0), seen.yes, seen.no, seen.none, seen.nil, seen.text, seen.list, seen.native(1, 2), seen[sym], seen[other], seen.got, seen.gone, seen.late());

// Names and properties that can't stand in a note, or that make it no class
const shapes = { dash: "a-b", long: "l".repeat(81), just: "j".repeat(80), digit: "1x", index: "3", empty: "", wide: "日本", latin: "é", space: "a b" };
for (const k in shapes) { const F = { dash: function () {}, long: function () {}, just: function () {}, digit: function () {}, index: function () {}, empty: function () {}, wide: function () {}, latin: function () {}, space: function () {} }[k]; F.prototype[shapes[k]] = k; console.log(k, new F()[shapes[k]]); }
function D1() {} D1.prototype["a-b"] = 1; function D2() {} D2.prototype["l".repeat(81)] = 2; function D3() {} D3.prototype["j".repeat(80)] = 3; function D4() {} D4.prototype["1x"] = 4; function D5() {} D5.prototype[3] = 5;
function D6() {} D6.prototype[""] = 6; function D7() {} D7.prototype["日本"] = 7; function D8() {} D8.prototype["é"] = 8; function D9() {} Object.defineProperty(D9.prototype, "fixed", { value: 9 });
console.log(new D1()["a-b"], new D2()["l".repeat(81)], new D3()["j".repeat(80)], new D4()["1x"], new D5()[3], new D6()[""], new D7()["日本"], new D8()["é"], new D9().fixed);
function Ro() {} Object.defineProperty(Ro.prototype, "got", { get() { return 1; } }); console.log(new Ro().got);

// Those that extend one another, in the ways that there are
function Base(n) { this.n = n; } Base.prototype.hi = function () { return "hi " + this.n; };
function Mid(n) { Base.call(this, n); } Mid.prototype = Object.create(Base.prototype); Mid.prototype.constructor = Mid; Mid.prototype.mid = 1;
function Low(n) { Mid.call(this, n); } Low.prototype = Object.create(Mid.prototype, { constructor: { value: Low, writable: true, configurable: true } }); Low.prototype.hi = function () { return "low " + Mid.prototype.hi.call(this); };
console.log(new Low(3).hi(), new Mid(2).hi(), new Base(1).hi(), new Low(4).mid, new Low(1) instanceof Base);
function Bare() {} Bare.prototype = Object.create(null); Bare.prototype.a = 1; console.log(new Bare().a);
function Strange() {} Strange.prototype = Object.create({ up: 5 }); console.log(new Strange().up);
function NoObject() {} NoObject.prototype = 5; console.log(new NoObject() instanceof Object, Object.getPrototypeOf(new NoObject()) === Object.prototype);
function ListProto() {} ListProto.prototype = [1, 2, 3]; console.log(new ListProto().length);
function Odd() {} Odd.prototype.constructor = 5; console.log(new Odd().constructor);
function Odder() {} delete Odder.prototype.constructor; console.log(new Odder().constructor === Object);
// Two with the same prototype, one that loses it, one that is made twice, and one that nobody calls with new
function One() {} function Two() {} Two.prototype = One.prototype; console.log(new One() instanceof Two, new Two() instanceof One);
function Three() {} Three.prototype = { constructor: One, t: 3 }; console.log(new Three().t, new One().constructor === One);
function Lost() {} Lost.prototype.a = 1; const l1 = new Lost(); Lost.prototype = { b: 2 }; console.log(l1.a, new Lost().b);
function Less() {} Less.prototype.a = 1; Less.prototype.b = 2; const l2 = new Less(); delete Less.prototype.a; console.log(l2.a, l2.b);
const make = k => { function Twice() { this.k = k; } Twice.prototype.get = function () { return this.k + k; }; return Twice; };
const T1 = make(1), T2 = make(2); console.log(new T1().get(), new T2().get());
function Never() {} Never.prototype.x = 1; console.log(typeof Never);
function ByClass(a) { this.a = a; } ByClass.prototype.twice = function () { return this.a * 2; }; class Sub extends ByClass { constructor() { super(21); } } console.log(new Sub().twice());
function Holds() {} Holds.prototype.K = class { z = 1; }; Holds.prototype.F = Base; const k = 5; Holds.prototype.cap = () => k + seen.x; console.log(new new Holds().K().z, new Holds().cap(), new (new Holds().F)(1).hi());
function Ring1() {} function Ring2() {} Ring1.prototype = Object.create(Ring2.prototype); Ring2.prototype.z = 1; console.log(new Ring1().z, new Ring2().z);
