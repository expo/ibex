// What compiled code remembers about built-in things, and what happens when the program changes them.
const any = JSON.parse('[1, 2.5, "text", true, null, [1, 2, 3], {"a": 1, "b": "x", "c": 2.5, "d": false}, [], {}]'), out = [];
const say = (...l) => out.push(l.map(String).join(" "));
function whole(x) { return Number.isSafeInteger(x); }
function list(x) { return Array.isArray(x); }
function view(x) { return ArrayBuffer.isView(x); }
function big(x) { return Math.max(x, 2); }
function own(x) { return Reflect.ownKeys(x).length; }
function is(x, C) { return x instanceof C; }
function sort(x) { return typeof x === "number" ? 1 : typeof x === "string" ? 2 : typeof x === "boolean" ? 3 : typeof x === "undefined" ? 4 : typeof x === "function" ? 5 : typeof x === "symbol" ? 6 : typeof x === "bigint" ? 7 : typeof x === "object" ? 8 : 9; }
function total(l) { let n = 0, s = ""; for (const x of l) { s += typeof x + ":" + x + ","; n++; } return n + s; }
function read(o, k) { return o[k]; }
class Plain {} class Sub extends Array {} class Odd { static [Symbol.hasInstance](x) { return x === 1; } }
const all = [...any, undefined, () => 1, Symbol("s"), 10n, new Plain(), new Sub(), new Date(0), new Map(), /x/, new Uint8Array(2), Object.create(null), class {}, new Proxy({}, {}), new Proxy(() => 1, {})];
const round = (w) => { for (const x of all) say(w, whole(x), list(x), view(x), sort(x), typeof x, is(x, Object), is(x, Array), is(x, Date), is(x, Plain), is(x, Map), is(x, Odd)); };
round("a"); round("b");
for (let i = 0; i < 40; i++) { whole(i); big(i); own(any[6]); }
const keep = Number.isSafeInteger; Number.isSafeInteger = (x) => "mine" + typeof x; say(whole(1)); Number.isSafeInteger = keep; say(whole(1), whole(1.5));
delete ArrayBuffer.isView; try { view(1); } catch (e) { say(e instanceof TypeError); }
Object.defineProperty(Math, "max", { get() { return (a, b) => a + "|" + b; } }); say(big(1), big(5));
Array.isArray = () => 7; say(list([]));
Object.defineProperty(Plain, Symbol.hasInstance, { value: (x) => x === 2.5 }); say(is(2.5, Plain), is(new Plain(), Plain), is({}, Plain));
function Old() {} const old = new Old(); say(is(old, Old), is({}, Old)); Old.prototype = {}; say(is(old, Old), is(new Old(), Old));
Object.setPrototypeOf(Array.prototype, Date.prototype); say(is([], Date), is(any[5], Date), is(new Sub(), Date)); Object.setPrototypeOf(Array.prototype, Object.prototype); say(is([], Date));
const grow = [1, 2, 3]; let n = 0; for (const x of grow) { if (n++ < 5) grow.push(x * 2); } say(grow.join());
const cut = [1, 2, 3, 4, 5]; const got = []; for (const x of cut) { got.push(x); cut.pop(); } say(got.join());
const hole = [1, , 3]; say(total(hole)); const named = [4, 5]; named.x = 1; say(total(named)); say(total("añ😀")); say(total(new Set([1, "2"]))); say(total(any[5])); say(total(new Map([[1, 2]]))); say(total(new Uint8Array([7, 8])));
const turns = any[5]; const seen = []; for (const x of turns) { if (x === 1) turns.name = "later"; seen.push(x); } say(seen.join(), turns.name);
const rec = { w: 1.5, h: 2, on: true, s: "t", u: undefined, z: null }; const keys = ["w", "h", "on", "s", "u", "z", "none", "toString"];
for (let i = 0; i < 3; i++) { for (const k of keys) say(k, typeof read(rec, k), read(rec, k) === rec.w); for (const k in any[6]) say(k, read(any[6], k)); rec.h += 0.5; rec.on = !rec.on; }
say(read(rec, "h"), read(rec, "on")); const wide = {}; for (let i = 0; i < 20; i++) wide["k" + i] = i; for (let i = 0; i < 20; i += 3) say(read(wide, "k" + i)); delete wide.k3; say(read(wide, "k3"), read(wide, "k" + 4));
Array.prototype[Symbol.iterator] = function* () { yield "own"; }; say(total([1, 2]), total(any[7]));
console.log(out.join("\n"));
