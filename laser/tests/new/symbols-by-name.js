// Symbols that a program asks for by a name are the same everywhere, and can be names of properties.
const tag = Symbol.for("comments");
const own = Symbol("comments");
function make(text, list) {
  const r = { text, size: text.length };
  r[tag] = list; r[Symbol.for("printed")] = new Set;
  return r;
}
function read(o) { const { [tag]: c, [Symbol.for("printed")]: p, text } = o; return `${text} ${c.length} ${p.size}`; }
function fill(o, n) { for (let i = 0; i < n; i++) o[Symbol.for("printed")].add(i % 7); return o; }
let out = [];
for (let i = 0; i < 40; i++) { const o = fill(make("t" + i, [i, i + 1]), i); if (i % 8 == 0) out.push(read(o)); }
console.log(out.join("; "));
const o = make("abc", [1]);
console.log(Object.keys(o).join(), JSON.stringify(o), Object.getOwnPropertySymbols(o).map(String).join());
console.log(tag === Symbol.for("comments"), tag === own, Symbol.for("com" + "ments") === tag, Symbol.for(["comm", "ents"].join("")) === tag);
console.log(Symbol.keyFor(tag), Symbol.keyFor(own), Symbol.keyFor(Symbol.for("printed")), tag.description, tag.toString());
const copy = { ...o, more: 1 }; const other = Object.assign({}, o);
console.log(copy[tag] === o[tag], other[tag] === o[tag], copy[Symbol.for("printed")] === o[Symbol.for("printed")], tag in o, own in o, Symbol.for("nothing") in o);
console.log(o[own], o[Symbol.for("nothing")], [1, 2][tag], [1, 2][own], "x"[tag]);
const name = ["prin", "ted"].join(""); console.log(o[Symbol.for(name)] === o[Symbol.for("printed")]);
// As the type of something, the way that React does it.
const ELEMENT = Symbol.for("react.element"), PORTAL = Symbol.for("react.portal");
function kind(x) { switch (x.$$typeof) { case ELEMENT: return "element"; case PORTAL: return "portal"; default: return "nothing"; } }
console.log([{ $$typeof: ELEMENT, a: 1 }, { $$typeof: PORTAL, a: 2 }, { $$typeof: Symbol.for("react.element"), a: 3 }, { $$typeof: Symbol("react.element"), a: 4 }, { $$typeof: 1, a: 5 }].map(kind).join());
console.log(typeof ELEMENT, new Map([[ELEMENT, 1]]).get(Symbol.for("react.element")), new Set([PORTAL]).has(ELEMENT));
try { new WeakMap().set(ELEMENT, 1); console.log("kept"); } catch (e) { console.log(e.name); }
// Properties under a symbol that come and go, and one with a getter.
const s = { a: 1 }; s[Symbol.for("x")] = 1; delete s[Symbol.for("x")]; console.log(Symbol.for("x") in s, s[Symbol.for("x")]);
const g = { get [Symbol.for("x")]() { return this.a; }, a: 5 }; console.log(g[Symbol.for("x")]);
class C { static [Symbol.for("x")] = 7; [Symbol.for("x")]() { return 8; } } console.log(C[Symbol.for("x")], new C()[Symbol.for("x")]());
console.log(Symbol.for() === Symbol.for("undefined"), Symbol.for(1) === Symbol.for("1"));
// Something used as a prototype takes another form, and is still read by names that are put together.
const table = { Identifier: ["a"], Literal: ["b", "c"], Call: [], If: ["t"], For: ["x"], While: ["w"], Do: ["d"], Try: ["y"], Throw: ["z"] };
function Fast() {} Fast.prototype = table; let n = 0; const names = Object.keys(table);
for (let i = 0; i < 90; i++) n += table[names[i % 9]].length + (table["Id" + (i % 2 ? "entifier" : "x")]?.length ?? 100) + (table["toString"] === Object.prototype.toString ? 1 : 0);
console.log(n, new Fast().Call.length, table[tag], table["1"]);
