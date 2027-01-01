// Numbers as names: which are indices, which have a text, and that the same number always leads to the same property, however it was written.
const show = (o) => Reflect.ownKeys(o).map((k) => typeof k === "symbol" ? k.toString() : JSON.stringify(k)).join(" ");
const some = [0, -0, 1, 255, 256, 257, -1, -2, -255, -256, -257, -258, -1000, 0.5, -0.5, 1.5, 1e21, 1e20, -1e21, 1e-7, 1e-6, 123456789012345680000, 4294967293, 4294967294, 4294967295, 4294967296, 4294967297,
  -4294967295, -4294967296, 2147483647, 2147483648, -2147483648, -2147483649, 9007199254740991, 9007199254740992, -9007199254740991, 5e-324, 1.7976931348623157e308, NaN, Infinity, -Infinity, 0.1 + 0.2, 100, 1e2, 99.99];
const o = {}; let n = 0;
for (const x of some) o[x] = ++n;
console.log(show(o));
console.log(some.map((x) => o[x]).join(" "));
console.log(some.map((x) => o[String(x)]).join(" "));
console.log(some.map((x) => o[`${x}`] === o[x] && (x in o) && Object.hasOwn(o, x) && Object.hasOwn(o, "" + x)).every(Boolean));
// Written another way it is another name.
for (const k of ["-0", "00", "01", "+1", "1.0", "1e21 ", "1E21", "1e+21", "-1.0", "4294967295.0", " 1", "0x1", "-256", "-0256", "Infinity ", "NaN"]) console.log(k, k in o, o[k]);
// The same as a list, where only whole numbers up to 4294967294 are places.
const l = [];
for (const x of [-1, -256, -257, 1.5, 1e21, 4294967295, 4294967296, -0]) l[x] = "at " + x;
console.log(l.length, show(l), l["-1"], l["-256"], l["-257"], l["1.5"], l["1e+21"], l["4294967295"], l["4294967296"], l[0], l["-0"]);
l[4294967294] = 1; console.log(l.length); delete l[4294967294]; l.length = 1; console.log(show(l));
try { l.length = 4294967296; } catch (e) { console.log(String(e)); }
// Counting down, again and again, with other names in between, so that those that nobody has any more go and come back.
let sum = 0;
for (let round = 0; round < 30; round++) {
  const t = {};
  for (let i = -300; i < 300; i += 1 + round % 3) { t[i] = i; t[i + 0.25] = round; }
  for (let i = -300; i < 300; i += 1 + round % 3) sum += t[i] + t[String(i)] + (t[i + 0.25] === round ? 1 : 0) + (delete t[i] ? 1 : 0) + (i in t ? 1000 : 0);
  sum += Object.keys(t).length;
}
console.log(sum);
// Classes, getters, symbols, Map (where a number is no text) and JSON.
class C { static [-1] = "a"; [-257]() { return "b"; } get [1e21]() { return "c"; } static 4294967295 = "d"; }
console.log(C[-1], C["-1"], new C()[-257](), new C()["-257"](), new C()[1e21], new C()["1e+21"], C[4294967295], show(C), show(C.prototype));
const m = new Map(some.map((x, i) => [x, i])); console.log(m.size, m.get(-1), m.get("-1"), m.get(0), m.get(NaN));
console.log(JSON.stringify({ [-1]: 1, [4294967295]: 2, [7]: 3, [1e21]: 4, [-256]: 5 }), show(JSON.parse('{"-1":1,"4294967294":2,"4294967295":3,"1e21":4,"1e+21":5,"3":6}')));
const u = new Uint8Array(3); u[-1] = 5; u["-0"] = 6; u[1.5] = 7; u[1e21] = 8; u["1E21"] = 9; u[4294967295] = 1; console.log(show(u), u[-1], u["-0"], u[1.5], u[4294967295], -1 in u, "-0" in u, 2 in u, "1E21" in u);
console.log(Object.entries({ b: 1, [-1]: 2, 2: 3, a: 4, 1: 5, 4294967295: 6, 4294967294: 7 }).join(" "));
