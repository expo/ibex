// Object(x) and Array.isArray from a variable, for values of all kinds.
const isArrayImpl = Array.isArray, is = Object.is; let later = x => typeof x === 'number';
class A { constructor(n) { this.n = n } } const s = Symbol('s'), big = 5n;
const all = [[1, 2], { length: 3 }, null, undefined, 'text', 7, true, new A(4), () => 1, new Map([[1, 2]]), s, big, new Proxy([1], {}), new Proxy({}, {}), /x/g, Object.create(null), new Uint8Array(3), Object('boxed'), new Date(5)];
const like = data => typeof Object(data).length === 'number';
const kind = x => { if (isArrayImpl(x)) return 'array'; return typeof x };
const same = x => Object(x) === x;
let n = 0; for (let i = 0; i < 400; i++) { const x = all[i % 9]; if (like(x)) n++; if (kind(x) === 'array') n += 10; if (same(x)) n += 100 }
console.log(n, all.map(like).join(), all.map(kind).join(), all.map(same).join());
const pick = f => all.map(x => f(x)).join(); console.log(pick(isArrayImpl), pick(later)); later = isArrayImpl; console.log(pick(x => later(x)));
console.log(typeof Object(1), Object('abc').length, Object(true).valueOf(), Object(s).description, typeof Object(big), Object(null) instanceof Object, Object(undefined) instanceof Object, Object().constructor === Object);
const a = [1]; Object(a).push(2); console.log(a.length, Object(a) === a); const o = Object(new A(1)); o.extra = 2; console.log(JSON.stringify(o), o.n + o.extra);
{ const Object = x => ({ length: x }); console.log(typeof Object(5).length, Object('q').length) }
console.log([[1], 2, 'x', [3]].filter(isArrayImpl).length, is(NaN, NaN), isArrayImpl(), isArrayImpl([1], 2));
