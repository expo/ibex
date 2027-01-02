// Instances that no constructor has seen: Object.create of the prototype of a class.
class Node { constructor(s, l) { this.start = s; this.end = 0; if (l) this.loc = { line: l }; } type = ""; size() { return this.end - this.start } }
const P = Node.prototype;
function clone(e) { const { type: t, start: s, end: i } = e, h = Object.create(P); h.type = t; h.start = s; h.end = i; if (e.extra) h.extra = e.extra; return h }
function other(e) { const h = Object.create(P); h.end = 7; h.start = e.start; return h }
const l = [];
for (let i = 0; i < 40; i++) { const n = new Node(i, i % 3); n.end = i * 2; n.type = "T" + i % 4; if (i % 5 == 0) n.extra = { raw: "r" + i }; l.push(n, clone(n), other(n), Object.create(P)) }
let sum = 0, names = {};
for (const n of l) { sum += n.start === undefined ? 1000 : n.size(); const k = Object.keys(n).join(); names[k] = (names[k] ?? 0) + 1; }
console.log(sum, names);
console.log(l.slice(4, 8), JSON.stringify(l.slice(0, 4)));
console.log(l.every(n => n instanceof Node), "type" in l[3], l[3].type, l[3].hasOwnProperty("start"), "start" in l[1], { ...l[2] }, Object.assign({}, l[3]));
// A class with a private name does not give it to such an object.
class Box { #v = 1; get v() { return this.#v } static has(o) { return #v in o } }
const b = [new Box, Object.create(Box.prototype)];
for (const x of b) { try { console.log(Box.has(x), x.v) } catch (e) { console.log(e.name) } }
class Sub extends Node { constructor() { super(1, 2); this.more = 3 } }
const q = [new Sub, Object.create(Sub.prototype)];
q[1].more = 4;
for (const x of q) console.log(x.more, x.start, x.loc?.line, x instanceof Node, Object.keys(x));
const made = Object.create(P, { start: { value: 5, enumerable: true } });
console.log(made.start, Object.keys(made), Object.getPrototypeOf(made) === P);
// Changing the prototype later is seen by all.
P.extra = "from the prototype";
console.log(l[3].extra, l[2].extra, l[0].extra.raw, Object.keys(l[3]));
