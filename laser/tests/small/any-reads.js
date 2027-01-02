// Reads from values of any kind: elements, properties, types, whether something is an array.
class Own { constructor(i) { this.type = "own" + i % 2; this.n = i; if (i % 4 === 1) this.maybe = i } get size() { return this.n * 2 } }
const objs = [{ type: "a", z: 1 }, { type: "b" }], strs = ["x", "yy", ""], nums = [1, 2.5, -0, NaN], ints = [3, 4, 5], mixed = [1, "two", null, undefined, { type: "in" }, [1, 2]], holes = [1, , 3], bools = [true, false], rows = [["p", 1], ["q", 2]];
const proxy = new Proxy([7, 8, 9], {}), proxy2 = new Proxy({ type: "proxied" }, { get: (t, k) => k === "type" ? "trapped" : t[k] });
const frozen = Object.freeze([1, 2]), extra = [5, 6]; extra.type = "extra"; const sub = new (class More extends Array {})(); sub.push(1, "s");
const vals = [objs, strs, nums, ints, mixed, holes, bools, rows, proxy, proxy2, frozen, extra, sub, "text", "ünï", 12, -1.5, true, false, null, undefined, new Own(0), new Own(1), new Own(5), { type: "a", z: 1 }, { type: undefined }, {}, Object.create(null), Object.create({ type: "up" }),
  new Uint8Array([1, 2, 3]), new Float64Array([0.5]), new Map([[1, 2]]), new Set("ab"), () => 1, function named(a) {}, Own, Symbol("s"), 10n, /re/g, new Date(0), new Error("e"), arguments_(1, 2), Object.assign([1], { 5: 6 }), new String("boxed"), new Number(4)];
function arguments_() { return arguments }
const f = (x) => typeof x === "string" ? "S" : typeof x === "number" ? "N" : typeof x === "function" ? "F" : typeof x === "undefined" ? "U" : typeof x == "object" ? "O" : typeof x;
const say = (x) => Object.is(x, -0) ? "-0" : typeof x === "symbol" ? "sym" : typeof x === "function" ? "fn" : typeof x === "bigint" ? x + "n" : Array.isArray(x) ? "[" + x.length + "]" : x !== null && typeof x === "object" ? "{" + (x.type ?? "") + "}" : String(x);
const keys = [0, 1, 2, -0, -1, 1.5, 3, 5, NaN, 2 ** 32, "0", "1", "type", "length", "z"];
const at = (o, k) => o[k], type = (o) => o.type, maybe = (o) => o.maybe, size = (o) => o.size, ctor = (o) => o.constructor, isA = (o) => Array.isArray(o);
function round() {
  const out = [];
  for (const v of vals) {
    let s = f(v) + (isA(v) ? "A" : "-") + typeof v;
    if (v != null) { s += " " + say(type(v)) + " " + say(maybe(v)) + " " + say(size(v)) + " " + say(ctor(v)?.name); for (const k of keys) s += "," + say(at(v, k)); }
    out.push(s);
  }
  return out.join("\n");
}
const first = round(); console.log(first); let same = 0; for (let i = 0; i < 60; i++) if (round() === first) same++; console.log(same);
objs.push("odd"); ints.push("text"); strs[1] = 5; nums.extra = 1; vals[21].maybe = "now"; delete vals[22].type; delete vals[24].type; vals[25].type = "set"; rows[0].push("third"); ints[9] = 1; Own.prototype.type = "from class"; console.log(round() === first, round()); 
Object.prototype.type = "everywhere"; console.log(round()); delete Object.prototype.type; console.log(round().length);
try { at(null, 0) } catch (e) { console.log(e.message) } try { type(undefined) } catch (e) { console.log(e.message) } const r = Proxy.revocable([], {}); r.revoke(); try { isA(r.proxy) } catch (e) { console.log(e.name) }
