// The short ways for lastIndex, constant fields, `in`, names of symbols and of iterators, with changes in between
"use strict";
let ran = 0; const hat = { v: 0 }; function any(x) { hat.v = x; return hat.v; }
function say(x) { return typeof x === "string" ? "'" + x + "'" : typeof x === "symbol" ? "sym" : Object.is(x, -0) ? "-0" : x !== null && typeof x === "object" ? "ob" : typeof x === "function" ? "fn" : typeof x === "bigint" ? x + "n" : String(x); }
function tried(f, a, b) { const n = ran; let r; try { r = say(f(a, b)); } catch (e) { r = e instanceof Error ? e.name : "thrown"; } return r + (ran === n ? "" : "*" + (ran - n)); }
let sum = 0, lines = []; function line(...a) { const s = a.join(" "); for (let i = 0; i < s.length; i++) sum = (Math.imul(sum, 31) + s.charCodeAt(i)) | 0; lines.push(s); if (lines.length === 6) { console.log(sum, lines.join(" | ")); lines = []; } }
// ---- lastIndex: on regular expressions, and on what isn't one
const getLast = (o) => o.lastIndex, setLast = (o, x) => { o.lastIndex = x; return o.lastIndex; };
class R extends RegExp { constructor(s, f) { super(s, f); this.mine = 1; } }
const g = /a+/g, y = /b/y, frozen = Object.freeze(/c/g), named = /d/g; named.extra = 1; const fixed = /e/g; Object.defineProperty(fixed, "lastIndex", { writable: false, value: 3 });
const res = [g, y, /z/, new RegExp("q", "g"), new R("r", "g"), frozen, named, fixed, { lastIndex: 5 }, { get lastIndex() { ran++; return 6; }, set lastIndex(x) { ran++; } }, [1], "text", 5, null, undefined, Object.create(g), Object.create({ lastIndex: 9 }), Object.freeze({ lastIndex: 1 }), new Proxy(/p/g, {}), function () { }, new Map()];
for (let round = 0; round < 6; round++) for (let i = 0; i < res.length; i++) {
	const o = any(res[i]); line("last", round, i, tried(getLast, o), tried(setLast, o, round), tried(setLast, o, "2"), tried(setLast, o, { valueOf() { ran++; return 1; } }), tried(getLast, o), tried(setLast, o, -1), tried(setLast, o, 0));
	if (o instanceof RegExp && !(i === 18) && !(i === 15)) { try { o.lastIndex = 1; const m = o.exec("xaabbccddeeqqrrz"); line("exec", i, m && m.index, o.lastIndex); } catch (e) { line("exec", i, e.name); } }
}
for (let i = 0; i < 300; i++) { const re = any(i % 3 ? /x(\d)/g : new RegExp("y", "g")); re.lastIndex = { i, valueOf() { return i % 4; } }; const junk = []; for (let j = 0; j < 10; j++) junk.push([j, {}]); if (i % 25 === 0) line("held", re.lastIndex.i, junk.length); }
// ---- fields that are the same in all objects of a kind, until one isn't
function make(i) { return { kind: "always", nothing: undefined, no: null, yes: true, num: 7, i }; }
const field = [(o) => o.kind, (o) => o.nothing, (o) => o.no, (o) => o.yes, (o) => o.num, (o) => o.i], names = ["kind", "nothing", "no", "yes", "num", "i"];
const objects = []; for (let i = 0; i < 30; i++) objects.push(make(i));
function look(what) { for (const o of [objects[0], objects[7], objects[29], make(5), {}, { kind: 1 }]) line(what, ...field.map((f) => tried(f, any(o))), ...names.map((k) => tried((a, b) => a[b], any(o), k.slice(0, 1) + k.slice(1))), ...names.map((k) => (k in o) + "" + Object.hasOwn(o, k) + o.propertyIsEnumerable(k))); }
look("same"); any(objects[7]).kind = "other"; look("one differs"); any(objects[29]).nothing = 1; look("another"); delete any(objects[0]).yes; look("one lacks it"); Object.defineProperty(any(objects[7]), "num", { get() { ran++; return 70; } }); look("a getter");
Object.freeze(any(objects[29])); line("frozen", tried((o) => { o.kind = 5; return o.kind; }, any(objects[29]))); look("frozen"); Object.setPrototypeOf(any(objects[0]), { yes: "above", more: 1 }); look("above");
// ---- in, for dictionaries, records, lists, maps and whatever is above
const dict = {}; for (let i = 0; i < 60; i++) dict["name" + i] = i; const small = {}; small["a" + 1] = 1; const nobody = Object.create(null); nobody["a" + 1] = 1; class Mine extends Map { get() { return "mine"; } } class List extends Array { first() { return this[0]; } }
const s1 = Symbol("one"), s2 = Symbol("two"); const withSym = { ["b" + 1]: 1 }; withSym[s1] = "s"; const above = { up: 1, [s2]: 2 }, heir = Object.create(above); heir["c" + 1] = 1;
const hosts = [dict, small, nobody, withSym, heir, { a1: 1 }, [1, 2], new List(3), new Map(), new Mine(), new Set(), function f() { }, class { static a1 = 1; }, /a/, new Date(0), new Uint8Array(3), [1, 2][Symbol.iterator](), new Map().keys(), (function* () { })(), "text", 5, new Error("e"), Object.freeze({ a1: 1 }), new Proxy({ a1: 1 }, { has(t, k) { ran++; return k in t; } })];
const asked = ["a1", "name7", "name" + 59, "name60", "b1", "c1", "up", "toString", "constructor", "length", "size", "get", "next", "0", "1", "01", "-1", "", "first", "lastIndex", "name", "prototype", "stack", "message", "description", s1, s2, Symbol.iterator, Symbol.toStringTag, Symbol.toPrimitive, 0, 1, 2.5, -0, null, undefined, true, { toString() { ran++; return "a1"; } }];
const has = (k, o) => k in o, read = (k, o) => k === "stack" ? typeof o[k] : o[k], del = (k, o) => delete o[k];
function ask(what) { for (let i = 0; i < hosts.length; i++) for (let j = 0; j < asked.length; j += 6) line(what, i, j, ...asked.slice(j, j + 6).map((k) => tried(has, any(k), any(hosts[i])) + ":" + tried(read, any(k), any(hosts[i])))); }
ask("first"); ask("again"); above.b1 = "now"; above[s1] = "sym now"; ask("above has more"); delete above.up; ask("and less"); for (const o of hosts.slice(0, 6)) { del("a1", o); del("name7", o); del(s1, o); } ask("taken away"); Object.setPrototypeOf(heir, dict); ask("another above"); dict[s2] = "in the dictionary"; small[s1] = 5; ask("symbols in dictionaries");
Mine.prototype.up = "class"; List.prototype.name60 = "list"; ask("classes have more");
// ---- names of symbols and iterators
const d = (x) => x.description, dp = (x) => x.defaultProps, nx = (x) => x.next, ts = (x) => x.toString, len = (x) => x.length, sz = (x) => x.size;
const things = [s1, Symbol(), Symbol.iterator, Symbol.for("reg"), [1][Symbol.iterator](), new Map([[1, 2]]).entries(), new Set([1]).values(), "ab"[Symbol.iterator](), (function* () { })(), 5n, 5, "text", true, [1, 2, 3], [1.5], ["a"], [[]], new List(4), new Array(5), new Mine([[1, 2]]), new Set([1, 2]), new WeakMap(), new Uint8Array(6), (function () { return arguments; })(1, 2), (a, b) => a];
for (let round = 0; round < 3; round++) { for (let i = 0; i < things.length; i++) line("thing", round, i, ...[d, dp, nx, ts, len, sz].map((f) => tried(f, any(things[i])))); if (round === 0) { any(things[4]).next = 1; any(things[5]).defaultProps = "own"; any(things[13]).push(4); any(things[14]).length = 0; any(things[15])[7] = 1; } }
// ---- what is built in changes at last. From here on the interpreter goes on alone
Symbol.prototype.defaultProps = "symbols"; Object.prototype.up = "all"; for (let i = 0; i < things.length; i++) line("last", i, ...[d, dp, nx, ts, len, sz].map((f) => tried(f, any(things[i])))); ask("all have more"); delete Object.prototype.up; ask("and not any more"); look("still"); while (lines.length) line("end");
