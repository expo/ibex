// `apply` and `Reflect.apply` with a function, a `this` and a list that nothing but the call leads to. With a collection at every chance what nobody holds is overwritten.
let made = 0, sum = 0; const churn = n => { const l = []; for (let i = 0; i < n; i++) l.push({ i, t: 'churn ' + i + made++ }); return l.length; };
const make = i => { const env = { name: 'env' + i, list: [i, 'x' + i] }; return function (...r) { churn(40); const s = env.name + env.list.join() + (this && this.tag) + r.map(x => x.k).join(); churn(20); return s + env.list[1] + env.name + (this && this.tag) + r[r.length - 1].k; }; };
const list = (i, n) => { const a = []; for (let j = 0; j < n; j++) a.push({ k: 'k' + i + j }); return a; }, hash = s => { for (let i = 0; i < s.length; i++) sum = Math.imul(sum, 31) + s.charCodeAt(i) | 0; };
const plain = (i, a) => make(i).apply({ tag: 'tag' + i }, a), method = (i, a) => Reflect.apply(make(i), { tag: 'tag' + i }, a);
for (let i = 0; i < 200; i++) { const a = list(i, 1 + i % 12); hash(plain(i, a)); hash(method(i, a)); hash(plain(i, list(i, 2))); hash(method(i, list(i, 12))); if (i % 40 === 0) console.log(method(i, a)); }
console.log(sum);
