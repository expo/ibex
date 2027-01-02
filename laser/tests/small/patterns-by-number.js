// A pattern can name elements by their number, and what has elements finds them by that only.
{
function g(l) { const { 0: z, 1: y = 7, 5: w } = l; return [z, y, w].join(); }
const l = [1, 4]; for (let i = 0; i < 3; i++) l.push(i); console.log(g(l));
const o = { 0: "a", 1: "b" }; console.log(g(o), g("text"), g(new Uint8Array(3)));
const { 0: q } = l; console.log(q); let s = 0; for (let i = 0; i < 100; i++) { const { 1: a, length } = l; s += a + length; } console.log(s);
let e; ({ 2: e } = l); console.log(e);
}
{
const l = [1, 4]; for (let i = 0; i < 3; i++) l.push(i);
const { "1": a, ...r } = l; console.log(a, Object.keys(r).join()); class A { constructor() { this[0] = "z"; } } const { 0: b } = new A(); console.log(b);
const [{ 0: c }, { 3: d = "dd" }] = [l, l]; console.log(c, d); const { length, [length - 1]: last } = l; console.log(last);
for (const { 0: k, 1: v } of new Map([["a", 1], ["b", 2]])) console.log(k, v);
for (const { 0: k, 1: v } of Object.entries({ x: 1, y: 2 })) console.log(k, v);
const m = /(\d)(\d)/.exec("a12"); const { 0: all, 1: one, index } = m; console.log(all, one, index); console.log((({ 0: x }) => x)(["p", "q"].map((x) => x + x)));
const { 0: p0 } = (function () { return arguments; })(8, 9); console.log(p0);
}
