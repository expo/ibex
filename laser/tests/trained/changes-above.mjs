// may give up: it changes what every function and list has from above
// What is above an object is remembered: it has to be right again after every change to it.
const out = []; const say = (...l) => out.push(l.map(x => typeof x === "symbol" ? "sym" : typeof x === "function" ? "fn" : Array.isArray(x) ? "[" + x + "]" : String(x)).join(" "));
function Old(a) { this.a = a; } Old.prototype.get = function () { return this.a; }; Old.count = 0;
function Sub(a) { Old.call(this, a); } Object.setPrototypeOf(Sub, Old); Sub.prototype = Object.create(Old.prototype); Sub.prototype.constructor = Sub;
class New { static s = 1; constructor(a) { this.a = a; } get g() { return this.a + 1; } }
const thing = { x: 1 }, lists = () => { const m = /(b)(c)/.exec("abcd"); m.type = "t"; return m; };
function* gen() { yield 1; yield 2; } function args() { return arguments; }
const probe = tag => {
  const o = new Old(1), s = new Sub(2), n = new New(3), d = new Date(5), g = gen(), a = args(7, 8, 9), l = lists(), m = new Map([[1, 2], [3, 4]]), t = new Set([5]), e = new Error("x"), b = Object("text"), f = () => 1, w = new WeakMap();
  say(tag, o instanceof Old, s instanceof Old, s instanceof Sub, o instanceof Sub, n instanceof New, n instanceof Old, d instanceof Old, d instanceof Date, thing instanceof Old, g instanceof gen, f instanceof Function, Sub instanceof Old);
  for (const x of [o, s, n, d, g, a, l, m, t, e, b, f, w, 5, true, "str", New, Old, Sub, thing, [1], /r/g]) say(typeof x, x.extra, x.then, x.size, x.length, x.type, x.index, x.next, x.count, x.s, x.g, x.call, x.push, x.stack === undefined, x.prototype === undefined, x[Symbol.toStringTag], x["1"], Object.prototype.toString.call(x), x.constructor && x.constructor.name);
  say(a[1], a.length, a[5], l[1], l.index, [].concat(l, a, [1], thing).length, `${d.valueOf()}${s.get()}`, s + "", +d, [...g], [...l].length, [..."añ"].length, d > 3, o == 5);
};
for (let i = 0; i < 300; i++) { out.length = 0; probe("start"); } const steps = [
  () => { Object.prototype.extra = 1; }, () => { delete Object.prototype.extra; }, () => { Number.prototype.then = 2; Boolean.prototype.then = 3; }, () => { Old.prototype.count = 4; }, () => { Old.count++; }, () => { Function.prototype.type = "ft"; }, () => { Array.prototype.index = "ai"; },
  () => { Object.getPrototypeOf(gen.prototype).next === undefined; gen.prototype.size = "gs"; }, () => { Date.prototype[Symbol.toStringTag] = "Dt"; }, () => { Old.prototype[Symbol.toStringTag] = "Ot"; }, () => { thing[Symbol.toStringTag] = "Tt"; }, () => { thing[Symbol.isConcatSpreadable] = true; thing.length = 2; },
  () => { Object.setPrototypeOf(Old.prototype, { extra: "above" }); }, () => { Object.setPrototypeOf(thing, Old.prototype); }, () => { Sub.prototype = { get() { return "new"; } }; }, () => { Object.defineProperty(Map.prototype, "size", { get() { return "own size"; }, configurable: true }); }, () => { Old.prototype.valueOf = () => 5; },
  () => { Old.prototype[Symbol.toPrimitive] = () => "prim"; }, () => { Object.defineProperty(New, Symbol.hasInstance, { value: x => x === 5 || x.a === 1, configurable: true }); }, () => { Object.setPrototypeOf(Sub, New); }, () => { Object.setPrototypeOf(Old, null); }, () => { Old.prototype = Date.prototype; }, () => { Function.prototype.call = undefined; }, () => { Set.prototype.next = 1; }, () => { String.prototype.then = "st"; },
];
console.log(out.join("\n")); for (const [i, f] of steps.entries()) { try { f(); } catch (e) { console.log(i, String(e)); } for (let k = 0; k < 3; k++) { out.length = 0; try { probe("step " + i); } catch (e) { say(e.name); } } console.log(out.join("\n")); }
