// Object.is in a variable, for all kinds of values, next to functions of the program and nothing at all in the same place.
const mine = (x, y) => x === y && (x !== 0 || 1 / x === 1 / y) || x !== x && y !== y;
const make = is => (a, b) => { if (!a || !b) return is(a, b); const k = Object.keys(a); for (let i = 0; i < k.length; i++) if (!Object.prototype.hasOwnProperty.call(b, k[i]) || !is(a[k[i]], b[k[i]])) return false; return is(k.length, Object.keys(b).length) };
const held = typeof Object.is === 'function' ? Object.is : mine;
const one = make(held), two = make(mine), odd = make((a, b) => a == b);
const o = { a: 1 }, s = 'te' + 'xt'.slice(0), big = 10n ** 20n;
const l = [[{ a: NaN }, { a: NaN }], [{ a: 0 }, { a: -0 }], [{ a: s + s }, { a: 'text' + 'text' }], [{ a: o }, { a: o }], [{ a: {} }, { a: {} }], [{ a: big }, { a: 10n ** 20n }], [{ a: 1n }, { a: 1 }], [{ a: undefined }, { a: null }],
  [{ a: undefined }, { b: undefined }], [{ a: 1, b: 2 }, { a: 1 }], [{ a: true }, { a: 1 }], [{ a: '' }, { a: '' }], [{ a: Symbol.iterator }, { a: Symbol.iterator }], [null, null], [undefined, null], [0, -0], ['', ''], [NaN, 0]];
for (let n = 0; n < 3; n++) for (const f of [one, two, odd]) console.log(l.map(x => +f(x[0], x[1])).join(''));
let f; const run = (a, b) => f(a, b);
for (const g of [Object.is, mine, undefined, null, 5, Object.is, (a, b) => 'own']) { f = g; try { console.log(String(run(1, 1))) } catch (e) { console.log(e.name) } }
const box = JSON.parse('{"a":1}'); for (const n of ['isArray', 'is']) try { console.log(n === 'is' ? box.is(1, 1) : box.isArray(1)) } catch (e) { console.log(e.name) }
