// Functions that pass on what they get: `arguments` or `...rest` to `apply`, a call or `new`.
var Class = { create: function () { return function () { this.initialize.apply(this, arguments); }; } };
var Vec = Class.create();
Vec.prototype = { initialize: function (x, y, z) { this.x = x ? x : 0; this.y = y ? y : 0; this.z = z ? z : 0; }, dot: function (o) { return this.x * o.x + this.y * o.y + this.z * o.z; } };
var Mat = Class.create();
Mat.prototype = { initialize: function (name, gloss, solid) { this.name = name; this.gloss = gloss; this.solid = solid; this.n = arguments.length; }, show: function () { return this.name + ":" + this.gloss + ":" + this.solid + ":" + this.n; } };
var sum = 0;
for (var i = 0; i < 3000; i++) { var a = new Vec(i, 1.5, 2), b = new Vec(1, i); sum += a.dot(b); }
console.log(sum);
console.log(new Mat("a", 0.5, true).show(), new Mat("b").show(), new Mat().show(), new Mat("c", 1, false, 4, 5).show(), new Mat("d", 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11).show());
function Base(a, b) { this.a = a; this.b = b; }
function Sub() { var self = Base.apply(this, arguments) || this; self.c = 3; return self; }
Sub.prototype = Object.create(Base.prototype); Sub.prototype.constructor = Sub;
for (var i = 0; i < 300; i++) { var s = new Sub(i, "t" + i); if (i % 100 == 0) console.log(s.a, s.b, s.c); }
function max(...l) { return Math.max(...l); }
function pass(f, ...l) { return f(...l); }
function make(C, ...l) { return new C(...l); }
class P { constructor(x, y = 7) { this.x = x; this.y = y; } get s() { return this.x + "/" + this.y; } }
class Q extends P { constructor(...l) { super(...l); this.q = l === undefined; } }
class R extends P { }
var t = 0;
for (var i = 0; i < 500; i++) { t += max(i, 3, 2.5) + pass(function (a, b) { return a - b; }, i, 1); t += make(P, i, 2).y; }
console.log(t, max(), max(1), make(P, "u").s, make(P).s, make(P, {}, []).s, new Q(1, 2).s, new R(4).s, new Q().s);
// An `apply` of the program gets a real list, which it can change.
var own = { apply: function (x, l) { l.push(x); return l.length + ":" + l.join(); } };
function toOwn(...l) { return own.apply(9, l); }
function toOwn2() { return own2.apply(9, arguments); }
var own2 = { apply: function (x, l) { return Object.prototype.toString.call(l) + l.length + x; } };
console.log(toOwn(), toOwn(1), toOwn(1, "b", null), toOwn2(), toOwn2(1, 2));
function either(k, ...l) { var f = k ? own : Math.max; return f.apply(k ? 5 : null, l); }
console.log(either(1, 2, 3), either(0, 2, 3), either(0), either(1));
// Things that go wrong on the way.
function none() { return this.missing.apply(this, arguments); }
try { none.call({}, 1, "x"); } catch (e) { console.log(e instanceof TypeError); }
try { none.call({ missing: 5 }, 1); } catch (e) { console.log(e instanceof TypeError); }
try { new Vec(1).nothing(); } catch (e) { console.log(e instanceof TypeError); }
function thrower(...l) { return bad(...l); }
function bad(a, b) { throw new RangeError(a + "|" + b); }
for (var i = 0; i < 3; i++) try { thrower(i, "z" + i); } catch (e) { console.log(e.message); }
// A getter that calls the same function again while it is looked up.
var depth = 0;
var G = Class.create();
G.prototype = { get initialize() { if (depth++ == 0) { var g = new G("in", 1); console.log(g.v); } return function (v, w) { this.v = v + w; }; } };
console.log(new G("out", 2).v, new G("later", 3).v);
// Later calls with other kinds of values.
var K = Class.create(); K.prototype = { initialize: function (v) { this.v = v; } };
var all = [1, 2.5, "t", null, undefined, true, [1, 2], { q: 1 }, function () { }, -0, NaN];
var out = []; for (var i = 0; i < 40; i++) out.push(new K(all[i % all.length], i).v); console.log(out.length, String(out[2]), out[7].q, 1 / out[9], out[10]);
// Objects alive only as arguments while a collection runs.
function Node2() { this.init.apply(this, arguments); }
Node2.prototype.init = function (l, r) { var junk = []; for (var i = 0; i < 50; i++) junk.push([i, "" + i]); this.l = l; this.r = r; this.j = junk.length; };
function tree(d) { return d == 0 ? new Node2({ k: d }, [d]) : new Node2(tree(d - 1), tree(d - 1)); }
function count(n) { return n.l instanceof Node2 ? count(n.l) + count(n.r) + 1 : n.l.k + n.r[0] + 1; }
for (var i = 0; i < 6; i++) console.log(count(tree(10)));
// `new Object()` is `{}`.
var D = new Object(); D.NONE = 0; D.FORWARD = 1; D.BACK = -1;
function pick(d) { return d == D.FORWARD ? "f" : d == D.BACK ? "b" : "n"; }
var s2 = ""; for (var i = 0; i < 9; i++) s2 += pick(i % 3 - 1); console.log(s2, JSON.stringify(D), Object.keys(D).length);
var o1 = new Object(), o2 = new Object(); o1.a = 1; console.log(o1 === o2, o2.a, o1 instanceof Object, Object.getPrototypeOf(o1) === Object.prototype);
var dict = new Object(); for (var i = 0; i < 20; i++) dict["k" + i % 7] = i; console.log(JSON.stringify(dict));
console.log(typeof new Object(5), new Object("ab").length, new Object(D) === D, new Object(null) !== null, JSON.stringify(new Object(undefined)));
class E2 extends Object { constructor() { super(); this.z = 1; } } console.log(new E2().z, new E2() instanceof E2);
var saved = Object; Object = function () { this.mine = 1; }; console.log(new Object().mine); Object = saved; console.log(new Object().mine);
