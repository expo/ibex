// What TypeScript and esbuild make of an enum, and literals of constants, with everything that can go wrong about taking their values early.
var State;
(function(State) { State[State["A"] = 0] = "A"; State[State["B"] = 1] = "B"; State["C"] = "see"; State[State["D"] = 1 << 4] = "D"; State[State["E"] = State.B | State.D] = "E"; State[State["F"] = -3] = "F"; })(State || (State = {}));
var Kind = ((Kind2) => { Kind2["X"] = "x"; Kind2[Kind2["Y"] = 7] = "Y"; return Kind2; })(Kind || {});
const Lit = { ONE: 1, TWO: "two", NO: null, YES: true, f: 5, un: undefined, list: [1, 2] };
function f(s) { switch (s) { case State.A: return 1; case State.B: return 2; case State.D: return Kind.Y; case State.C: return "c"; case State.E: return "e"; case State.F: return "f"; default: return Kind.X; } }
console.log([0, 1, 16, "see", 17, -3, 5].map(f).join(), State[1], State[17], State[-3], Kind[7], Kind.Z, State.toString === Object.prototype.toString, typeof State.A);
function g(x) { return x === Lit.ONE ? "one" : x === Lit.TWO ? "two" : x === Lit.NO ? "no" : x === Lit.YES ? "yes" : x === Lit.un ? "un" : Lit.list.length; }
console.log([1, "two", null, true, undefined, 9].map(g).join());
// Before it is there.
function early(s) { return s === Late.A ? "a" : s === Late.B ? "b" : "none"; }
function tryIt(f, ...a) { try { return f(...a); } catch (e) { return e.constructor.name + ": " + e.message; } }
console.log(tryIt(early, 1));
var Late;
console.log(tryIt(early, 1));
(function(Late) { Late[Late["A"] = 0] = "A"; Late[Late["B"] = 1] = "B"; })(Late || (Late = {}));
console.log(tryIt(early, 1), tryIt(early, 0), tryIt(early, 2));
function early2(s) { return s === Later.A ? "a" : s === Later.B ? "b" : "none"; }
console.log(tryIt(early2, 1));
const Later = { A: 0, B: 1 };
console.log(tryIt(early2, 1));
// A look in one branch says nothing about the other one, nor does one in what catches.
function branches(p, s) { let r = 0; if (p) r = Soon.A; else r = 10; try { r += s ? Soon.B : 100; } catch (e) { r += "!"; } return r + "," + (p ? Soon.C : 0); }
console.log(tryIt(branches, true, true), tryIt(branches, false, true), tryIt(branches, false, false), tryIt(branches, true, false));
var Soon;
(function(Soon) { Soon[Soon["A"] = 3] = "A"; Soon[Soon["B"] = 4] = "B"; Soon[Soon["C"] = 5] = "C"; })(Soon || (Soon = {}));
console.log(tryIt(branches, true, true), tryIt(branches, false, true), tryIt(branches, false, false), tryIt(branches, true, false));
// A value that was read before the object was there.
var Old; function old() { const o = Old; fill(); return tryIt(() => o.A) + "," + tryIt(() => Old.A); }
function fill() { (function(Old) { Old[Old["A"] = 8] = "A"; })(Old || (Old = {})); }
console.log(old(), old());
// Someone changes it, hands it on, or calls something on it.
var Ch; (function(Ch) { Ch[Ch["A"] = 1] = "A"; })(Ch || (Ch = {}));
function ch() { return Ch.A; } console.log(ch()); Ch.A = 2; console.log(ch());
var Gone; (function(Gone) { Gone[Gone["A"] = 1] = "A"; })(Gone || (Gone = {}));
function change(o) { o.A = 5; } function gone() { return Gone.A; } console.log(gone()); change(Gone); console.log(gone());
var Two; (function(Two) { Two[Two["A"] = 1] = "A"; })(Two || (Two = {})); (function(Two) { Two[Two["B"] = 2] = "B"; Two["A"] = 9; })(Two || (Two = {}));
function two() { return Two.A + "," + Two.B; } console.log(two());
const Own = { A: 1, inc() { this.A++; return this.A; } }; function own() { return Own.A; } console.log(own(), Own.inc(), own());
const Get = { get A() { return ++n; }, B: 2 }; let n = 0; function get() { return Get.A + Get.B; } console.log(get(), get());
const Del = { A: 1, B: 2 }; function del() { return Del.A; } console.log(del(), delete Del.A, del());
const Low = { A: 1, B: 2 }; { const o = Low; o.B = 7; } console.log((() => Low.B)());
const Twice = { A: 1, A: 2 }; console.log((() => Twice.A)());
const Proto = { __proto__: { P: 4 }, Q: 5 }; console.log((() => Proto.P + Proto.Q)());
const Comp = { ["A"]: 1, B: 2 }; console.log((() => Comp.A + Comp.B)());
let Again = { A: 1 }; function again() { return Again.A; } console.log(again()); Again = { A: 2 }; console.log(again());
// Names of what every object has, computed ones, and `in`.
var Odd; (function(Odd) { Odd[Odd["constructor"] = 0] = "constructor"; Odd[Odd["ok"] = 1] = "ok"; })(Odd || (Odd = {}));
console.log((() => Odd.constructor + Odd.ok)(), "ok" in Odd, 1 in Odd, "no" in Odd, ["ok", "constructor", 1, 0].map((k) => Odd[k]).join());
var Out; (function(Out) { Out[Out["P"] = 1] = "P"; Out["Q"] = "q"; })(Out || (Out = {}));
console.log(Object.keys(Out).length, JSON.stringify(Out), (() => Out.P + Out.Q)());
class Lexer { constructor() { this.state = Soon.A; } step(c) { switch (this.state) { case Soon.A: this.state = Soon.B; break; case Soon.B: this.state = c ? Soon.C : Soon.A; break; case Soon.C: this.state = Soon.A; return true; } return false; } }
{ const l = new Lexer(); let n = 0; for (let i = 0; i < 100; i++) n += l.step(i % 5); console.log(n, l.state); }
for (const k in Soon) if (k > 4) console.log(k, Soon[k]);
// In a loop, and in a function that waits.
let sum = 0; for (let i = 0; i < 1000; i++) sum += i % 3 === Soon.A - 3 ? Soon.B : Soon.C; console.log(sum);
async function wait(x) { let r = Soon.A; await x; r += Soon.B; await x; return r + Soon.C; } wait(1).then((x) => console.log(x));
function* steps() { yield Soon.A; yield Soon.B; } console.log([...steps()].join());
