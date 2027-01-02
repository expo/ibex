// What went wrong in programs that are written as Laser (SAY=1): the truth of a big integer, properties of numbers, characters of a text that grows, a name with a line break.
const f = a => !a, g = a => a ? 1 : 2, h = a => (a && 3), k = a => { while (a) return 1; return 0; };
for (const v of [0n, 1n, -5n, "", "a", 0, -0, NaN, 1, null, undefined, {}, [], false, true]) console.log(typeof v, f(v), g(v), String(h(v)), k(v));
const t = (f) => { try { return String(f()); } catch (e) { return e.name + ": " + e.message; } };
const put = (o) => { o.x = 1; return 2; }, at = (o, k) => { o[k] = 1; return 3; };
console.log(t(() => { (5).x = 1; }), t(() => { (5)[0] = 1; }), t(() => { "abc".x = 1; }), t(() => { true.x = 1; }));
for (const v of [5, 1.5, "abc", true, {}, [1], null, undefined, 3n, Symbol("s")]) console.log(typeof v, t(() => put(v)), t(() => at(v, "y")), t(() => at(v, 0)), t(() => at(v, "length")));
const sum = s => { let h = 7; for (let i = 0; i < s.length; i++) h = (h * 31 + s.charCodeAt(i)) >>> 0; return s.length + ":" + h; };
class Out { constructor() { this.text = ""; this.wide = "\u4e2d"; this.parts = ["", ""]; this.map = { a: "" }; } add(x) { this.text += x; this.wide += x; } at(i, x) { this.parts[i] += x; } named(k, x) { this.map[k] += x; } }
const o = new Out();
for (let i = 0; i < 300; i++) { o.add("line " + i + ";"); o.at(i & 1, i % 7 ? "x" + i : ""); o.named("a", i); if (i % 60 === 0) console.log(sum(o.text), sum(o.wide), sum(o.parts[0]), sum(o.map.a)); }
console.log(sum(o.text), sum(o.wide), sum(o.parts[0]), sum(o.parts[1]), sum(o.map.a), sum(o.text.slice(100, 900)));
const names = { "b\r#error in a name": x => x + 2, "c\u2028pub fn x():": x => x + 3, "d\u0000\u0085e": x => x + 4 };
let n = 0; for (let i = 0; i < 30; i++) for (const k of Object.keys(names)) n = names[k](n); console.log(n);
