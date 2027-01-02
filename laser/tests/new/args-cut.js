// `slice.call(arguments, k)` and other functions that get `arguments` that way.
const slice = [].slice, out = [], log = (...l) => out.push(l.map((x) => JSON.stringify(x) ?? "undefined").join(" "));
function make(type, props, child) { const o = {}, n = arguments.length; for (const k in props) o[k] = props[k]; if (n > 2) o.children = n > 3 ? slice.call(arguments, 2) : child; return { type, o, n }; }
function all() { return slice.call(arguments); }
function some(a) { return Array.prototype.slice.call(arguments, 1); }
function from(k, a, b) { return slice.call(arguments, k); }
function late(a, b) { a = "changed"; return slice.call(arguments, 0).concat(a); }
function shift(a) { const x = [].shift.call(arguments); return [x, arguments.length, arguments[0]]; }
function shiftLast(a, b) { const n = arguments.length; return [n, [].shift.call(arguments)]; }
function join(a) { return [].join.call(arguments, "-"); }
function mine(f, a) { return f.call(arguments, 1); }
function twice(a) { return [slice.call(arguments, 1), slice.call(arguments, 2)]; }
function loop(a, b) { const l = []; for (let i = 0; i < 3; i++) l.push(slice.call(arguments, i)); return l; }
function sum(a, b) { let s = 0; const l = slice.call(arguments, 1); for (let i = 0; i < l.length; i++) s += l[i]; l.push(1); return s + l.length; }
function text(t) { const l = slice.call(arguments, 1); let i = 0; return t.replace(/%s/g, () => l[i++]); }
const nested = (...a) => (function (x) { return slice.call(arguments, 1); })(...a);
let sums = 0;
for (let r = 0; r < 300; r++) {
  make("a", null); make("b", { id: r }, "x"); make("c", { id: r, cls: "q" }, "x", r, { k: r }); all(1, 2, 3); some(1); some(1, "b", null); sums += sum(r, 1, 2, 3) + sum(1) + sum(0.5, 0.25, 1.5); text("a %s b %s", r, "z");
}
log(make("a", null), make("b", { id: 1 }, "x"), make("c", { id: 2 }, "x", 1, { k: 1 }), make("d", {}, undefined, undefined), sums);
log(all(), all(1), all(1, "2", null, undefined, [3], { a: 1 }), all(1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12));
log(some(), some(1), some(1, 2), some(...Array.from({ length: 20 }, (_, i) => i)));
log(from(0), from(1, 2), from(-1, 2, 3), from(-2, 2, 3, 4), from(1.5, 2, 3), from(NaN, 2), from("2", 2, 3), from(undefined, 1), from(9, 1), from(null, 5));
log(late(1, 2, 3), shift(1, 2, 3), shift(), shiftLast(4, 5, 6), join(1, "b", 3), twice(1, 2, 3), loop(1, 2, 3, 4), nested(1, 2, 3));
log(mine(function (x) { return [this.length, this[1], x, Object.prototype.toString.call(this), arguments.length]; }, "arg"), mine((x) => x, 1), mine(slice, 2, 3));
const bad = (f) => { try { return f(); } catch (e) { return e.constructor.name; } };
log(bad(() => mine(5)), bad(() => mine({}, 1)), bad(() => mine(null)), bad(() => mine({ call: 5 })), mine({ call: (a, b) => [a.length, b] }, 1, 2), text("a %s", "$&"));
function viaVar() { const a = arguments; return a.length > 1 ? slice.call(a, 1) : a.length; }
function Ctor(a) { this.rest = slice.call(arguments, 1); } log(viaVar(1), viaVar(1, 2, 3), new Ctor(1, 2, 3), new Ctor());
function caught(a) { try { return slice.call(arguments, { valueOf() { throw new Error("k"); } }); } catch (e) { return [e.message, slice.call(arguments, 0)]; } } log(caught(1, 2));
const was = Array.prototype.slice; Array.prototype.slice = function () { return "other " + this.length; }; log(some(1, 2, 3)); Array.prototype.slice = was;
const call = Function.prototype.call; Function.prototype.call = function (...a) { return "call " + a[0].length; }; const l1 = all(1, 2), l2 = some(1, 2, 3); Function.prototype.call = call; log(l1, l2, all(1, 2));
console.log(out.join("\n"));
