// JSON texts with many objects of the same names, with some that differ, and what the program does to those objects afterwards.
const out = [], show = (x) => out.push(JSON.stringify(x));
const rows = Array.from({ length: 60 }, (_, i) => ({ id: i, name: "n" + i, price: i / 4, tags: ["a", i], nested: { x: i, y: { z: -i } }, none: null, yes: i % 2 === 0 }));
const text = JSON.stringify(rows), back = JSON.parse(text); show(JSON.stringify(back) === text);
let sum = 0; for (const r of back) { r.price += 1; r.extra = r.id * 2; r.more = r.nested.y.z; sum += r.price + r.extra + r.more + r.nested.x + Object.keys(r).length; } show(sum); show(back[7]);
for (let k = 0; k < 20; k++) { const l = JSON.parse(text); for (const r of l) { delete r.name; r["k" + k] = k; if (k % 3 === 0) Object.freeze(r); if (k % 4 === 0) for (let i = 0; i < 40; i++) try { r["p" + i] = i; } catch {} } if (k % 5 === 0) { show(l[3]); show(Object.keys(l[59]).join()); } }
// Names that are numbers, empty, twice there, in another order, with escapes, 16-bit ones, and `__proto__`, which is a name like any other here.
const odd = '[{"b":1,"a":2},{"b":1,"a":2},{"a":1,"b":2},{"2":"two","1":"one","x":0},{"2":"two","1":"one","x":0},{"2":"two","1":"one","x":0},{"":1,"q":2},{"":1,"q":2},{"":1,"q":2},{"d":1,"e":2,"d":3},{"d":1,"e":2,"d":3},{"d":1,"e":2,"d":3},{"__proto__":5,"c":1},{"__proto__":{"h":1},"c":1},{"__proto__":{"h":1},"c":1},{"a\\"b":1,"\\u0061":2},{"a\\"b":1,"\\u0061":2},{"a\\"b":1,"a":2}]';
for (let k = 0; k < 4; k++) { const l = JSON.parse(odd); show(l); show(l.map((o) => Object.keys(o).join("|") + (Object.getPrototypeOf(o) === Object.prototype) + ("h" in o) + Object.hasOwn(o, "__proto__") + o.toString())); }
const wide = '[{"ключ":1,"b":"ж"},{"ключ":2,"b":"з"},{"ключ":3,"b":"и"}]'; show(JSON.parse(wide).map((o) => o["ключ"] + o.b)); show(JSON.parse('[{"aa":1,"a":2},{"aa":3,"a":4},{"a":5,"aa":6},{"aaa":7,"a":8},{"aa":9}]').map((o) => [o.a, o.aa, o.aaa]));
// As a table: many names, each once. And with a function that looks at each of them.
const table = {}; for (let i = 0; i < 3000; i++) table["key" + i * 7] = { ["only" + i]: i }; const t = JSON.parse(JSON.stringify(table)); let n = 0; for (const k in t) for (const q in t[k]) n += t[k][q]; show([n, Object.keys(t).length]);
show(JSON.parse(text, function (k, v) { return k === "tags" ? undefined : typeof v === "number" ? v + 1 : v; }).slice(0, 2));
const same = (a, b) => { a.id = 1; b.id = 2; return a.id + b.id; }; for (let i = 0; i < 50; i++) n += same(JSON.parse('{"id":5,"v":6}'), { id: 5, v: 6 }); show(n);
for (const bad of ['{"a":1,}', '{"a" 1}', '{a:1}', '{"a":1', '[{"a":1},{"a":2},{"a":}]', '{"a":1]', '{"a', '{"a":1}}', "{", '{"a":{"b":[{"c":1},{"c":]}}']) try { show(JSON.parse(bad)); } catch (e) { out.push(e.name + ": " + e.message); }
class C { constructor(o) { Object.assign(this, o); } } show(JSON.parse(text).slice(0, 3).map((r) => new C(r))); show(structuredClone(JSON.parse(text)[1])); const { id, ...rest } = JSON.parse(text)[4]; show([id, rest]);
console.log(out.join("\n"));
