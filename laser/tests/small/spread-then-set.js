// Properties that come after a spread part and win over it.
const o = { a: 2, b: 3, c: 4, e: undefined, f: null, g: false };
const m = { ...o, a: 1, b: 7, d: 5, h: -0, i: Symbol("foo"), j: o };
console.log(m.a, m.b, m.c, m.d, m.hasOwnProperty("e"), m.f, m.g, Object.is(m.h, -0), m.i.toString(), m.j === o, Object.keys(m).length);
(function (obj) { console.log(obj.a, obj.hasOwnProperty("e"), obj.i.toString(), Object.keys(obj).length) }.apply(null, [{ ...o, a: 1, b: 7, d: 5, h: -0, i: Symbol("foo"), j: o }]));
