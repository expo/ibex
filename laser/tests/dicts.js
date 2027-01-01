// Objects used as dictionaries, computed names, spread, Object.*, JSON.parse and text split by a pattern.
const show = (name, x) => console.log(name + ": " + JSON.stringify(x));
const count = {};
for (const w of "one two three two three three".split(" ")) count[w] = (count[w] || 0) + 1;
show("count", count);
show("keys", Object.keys(count));
show("values", Object.values(count));
show("entries", Object.entries(count));
show("missing", [count.four === undefined, count["o" + "ne"], count.two]);
delete count.two;
show("deleted", [Object.keys(count), count.two === undefined]);
count.two = 7;
show("back", count);
// Names that are numbers come first, in order.
const nums = {};
nums.z = 1; nums["10"] = 2; nums["9"] = 3; nums.a = 4; nums["007"] = 5; nums[3] = 6; nums["4294967295"] = 7; nums["-1"] = 8; nums[0] = 9;
show("numbers", nums);
show("by number", [nums[3], nums["9"], nums[10], nums["007"]]);
const many = {};
for (let i = 40; i > 0; i--) many["k" + i] = i;
for (let i = 20; i > 0; i--) many[i * 2] = -i;
show("many", [Object.keys(many).length, Object.keys(many).slice(0, 5), Object.keys(many).slice(18, 23), many.k7, many[14], many["k" + 40], many.k41 === undefined]);
// Computed names in literals and reads.
const A = "alpha", B = "beta";
const table = { [A]: (x) => x + 1, [B]: (x) => x * 2 };
for (const n of [A, B]) show(n, table[n](20));
const pick = (o, name) => o[name];
const rec = { id: 7, title: "seven", ok: true, none: null, f: 1.5 };
for (const n of ["id", "title", "ok", "none", "f", "nope"]) console.log(n + " -> " + pick(rec, n));
const made = (k, v) => ({ first: 0, [k]: v, last: 9 });
show("made", [made("x", 1), made("first", 2), made("last", 3), made("5", 4)]);
// Own properties.
const own = (o, p) => Object.prototype.hasOwnProperty.call(o, p) ? o[p] : undefined;
show("own", [own(rec, "id"), own(rec, "zip") === undefined, own(count, "one"), own(count, "nine") === undefined, count.hasOwnProperty("three"), Object.hasOwn(rec, "title")]);
// Spread.
const base = { a: 1, b: 2, c: undefined };
const over = { b: 20, d: 4 };
show("spread", { ...base, ...over });
show("spread 2", { x: 0, ...over, b: 5, ...base });
const opts = (o) => ({ size: 10, name: "n", ...o, tail: 1 });
show("options", [opts({}), opts({ size: 5 }), opts({ name: "z", extra: true }), opts(undefined)]);
let grown = {};
for (const f of ["title", "body", "tags"]) grown = { ...grown, [f]: f.length };
show("grown", grown);
show("reduced", ["p", "q", "p"].reduce((o, k) => ({ ...o, [k]: (o[k] || 0) + 1 }), {}));
const target = { id: 1, name: "t" };
const extra = {};
extra["na" + "me"] = "u"; extra.more = 3;
Object.assign(target, extra);
show("assigned", target);
show("assigned 2", Object.assign({}, rec, { id: 8 }));
const bare = Object.create(null);
for (const k of ["x", "y", "x"]) bare[k] = (bare[k] || 0) + 1;
show("bare", [bare, bare.toString === undefined]);
// Reading JSON.
const text = JSON.stringify({ list: [1, -2.5, 1e21, 0, 123456789012], nested: { a: { b: [true, false, null] } }, "quote\"d": "line\nbreak\ttab \\ / \u00e9 \u4f60 \ud83d\ude00", empty: {}, none: [] });
const back = JSON.parse(text);
show("round trip", back);
console.log(JSON.stringify(back) === text);
show("parts", [back.list[1], back.nested.a.b[0], back.nested.a.b.length, back.empty.x === undefined, back["quote\"d"].length]);
const rows = JSON.parse('[{"id":1,"tags":["a","b"],"score":0.5},{"id":2,"tags":[],"score":12.25,"extra":"x"},{"score":-0.001,"id":3,"tags":["c"]}]');
for (const r of rows) console.log(r.id + " " + r.tags.join("+") + " " + r.score + " " + r.extra);
show("mapped", rows.map((r) => ({ id: r.id, n: r.tags.length, up: r.tags.map((t) => t.toUpperCase()) })));
show("filtered", rows.filter((r) => r.score > 0).map((r) => r.id));
show("sum", rows.reduce((a, r) => a + r.score, 0));
show("escapes", JSON.parse('"\\u0041\\n\\/\\\\ \\ud83d\\ude00 \\u00e9"'));
show("numbers", JSON.parse("[0.1, 1.7976931348623157e308, 5e-324, 123456789.123456789, 9007199254740993, -0, 100, 1E3, 2.50]"));
show("twice", JSON.parse('{"a":1,"b":2,"a":3,"2":"x","1":"y"}'));
show("spaces", JSON.parse(' { "a" : [ 1 , 2 ] , "b" : { } } '));
show("simple", [JSON.parse("true"), JSON.parse("null"), JSON.parse('""'), JSON.parse("12")]);
for (const v of JSON.parse('["s", 5, true, null]')) console.log(typeof v + " " + v + " " + (v == null ? "-" : v.toString()));
// Splitting by a pattern.
const re = /[\n\r\p{Z}\p{P}]+/u;
show("split", "Hello, world! It's (a) test\u2014of\u00a0splitting... ok".split(re));
show("split ends", [", a b ,".split(re), "".split(re), "abc".split(re), "!!".split(re)]);
show("split wide", "\u4f60\u597d\uff0c\u4e16\u754c\u3002 x\ud83d\ude00y z".split(re));
show("split digits", "a1b22c333d".split(/\d+/));
show("split comma", "a , b,c ,d".split(/ *, */));
show("split csv", "k=v;k2=v2;;x".split(/[;=]/));
// More of the array functions.
show("flatMap", [1, 2, 3].flatMap((x) => [x, x * 10]));
show("flatMap 2", ["a b", "c"].flatMap((x) => x.split(" ")));
show("flatMap 3", [1, 2, 3].flatMap((x) => x * 2));
show("reduce", [3, 9, 4].reduce((a, b) => Math.max(a, b)));
const sorted = Object.keys({ pear: 1, apple: 2, fig: 3 }).sort();
show("sorted", sorted.map((k) => k + "!").join(","));
// Rows of different things.
const row = (i) => [i, "n" + i, { i }];
const [p, q, { i: z }] = row(4);
show("row", [p, q, z, row(5).length, row(6)]);
const path = [];
path.push([1, "x"]); path.push([2, "y"]);
const [num, str] = path[path.length - 1];
show("path", [num + 1, str + "!", path]);
let sw = [1, "a"]; sw[0] = 5; sw[1] = "b";
show("changed", sw);
// Whole numbers come first in objects with a fixed set of names too.
show("fixed", { b: 1, "10": 2, a: 3, "2": 4 });
show("fixed keys", Object.keys({ z: 1, 1: 2, 0: 3 }));
const gone = { a: 1, b: 2, 3: 4 };
for (const k of ["a", 3, "zz"]) delete gone[k];
show("gone", gone);
// Taking from an empty array when nobody looks at the result.
const none = [];
none.pop(); none.shift(); none[3];
show("none", none);
let emptied = 0;
for (const list of [[1, 2, 3], []]) { while (list.length) { list.pop(); emptied++; } list.pop(); }
show("emptied", emptied);
