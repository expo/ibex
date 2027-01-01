// More than eight values out of a list, for a function that nothing but the call leads to, with a `this` that nothing else leads to either. With a collection at every chance what nobody holds is overwritten.
let made = 0, sum = 0; const churn = n => { const l = []; for (let i = 0; i < n; i++) l.push({ i, t: 'churn ' + i + made++ }); return l.length; };
const make = i => { const env = { name: 'env' + i, list: [i, 'x' + i] }; return function (...r) { churn(40); const s = env.name + env.list.join() + (this && this.tag) + r.map(x => x.k).join(); churn(20); return s + env.list[1] + env.name + (this && this.tag) + r[r.length - 1].k; }; };
const list = (i, n) => { const a = []; for (let j = 0; j < n; j++) a.push({ k: 'k' + i + j }); return a; }, hash = s => { for (let i = 0; i < s.length; i++) sum = Math.imul(sum, 31) + s.charCodeAt(i) | 0; };
// What is called can be anything, so the compiler can't know it.
const other = [make, () => String.fromCharCode, () => Math.max, i => (...r) => 'arrow' + i + r.length + churn(9), i => make(i).bind({ tag: 'bound' + i }), () => class { constructor() { churn(3); } }, () => 5, i => ({ make }).make(i)];
const found = i => other[i % 8](i), call = (f, a) => f(...a), on = (o, k, a) => o[k](...a), tries = (f, x, y, z) => { try { return String(f(x, y, z)); } catch (e) { return e.constructor.name; } };
const plain = (i, a) => tries(call, found(i), a), method = (i, a) => tries(on, [{ tag: 'tag' + i, f: found(i) }, { f: found(i + 1), tag: 'k' + i, g: 1 }, Object.assign([i], { f: found(i), tag: 'l' + i })][i % 3], 'f', a);
for (let i = 0; i < 200; i++) { const a = list(i, 9 + i % 5); hash(plain(i, a)); hash(method(i, a)); hash(plain(i, list(i, 10))); hash(method(i, list(i, 12))); if (i % 40 === 0) console.log(method(i, a)); }
console.log(sum);
