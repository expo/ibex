// Getters that `bind` made without any argument, with one and with two: what looks for a bound name may only read an argument that is there.
function own(key) { return this[key]; } function first() { return this.a; } const out = [];
const from = { a: 'a of from', b: 'b of from' }, keep = [];
const o = {}; for (const [k, f] of [['none', first.bind(from)], ['one', own.bind(from, 'b')], ['two', own.bind(from, 'a', 'b')], ['empty', own.bind(from)], ['far', own.bind(from, 'b').bind(null)]]) Object.defineProperty(o, k, { get: f, enumerable: true });
const read = (o, k) => o[k]; let n = 0;
for (let i = 0; i < 3000; i++) { keep[i & 63] = [first.bind({ a: i })]; for (const k in o) { const v = read(o, k); n += v === undefined ? 1 : v.length; } }
console.log(n, o.none, o.one, o.two, o.empty, o.far, `${{ ...o }.none}`);
