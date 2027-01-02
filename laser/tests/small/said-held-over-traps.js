// Getters, traps, `valueOf` and the like can create a lot. What a compiled function holds meanwhile, and nobody else, has to be there after it.
const much = (n) => { let l = null; for (let i = 0; i < n; i++) l = [new Array(200).fill(i), l && l[0]]; return l[0][0]; };
const f = () => { }; Object.defineProperty(f, 'prototype', { get() { much(300); return Array.prototype; } });
const p = new Proxy({}, { getPrototypeOf() { much(300); return null; }, get(_, k) { return much(200) + String(k); }, has(_, k) { much(200); return k === 'yes'; }, ownKeys() { much(200); return ['a', 'b']; }, getOwnPropertyDescriptor() { much(100); return { value: 1, enumerable: true, configurable: true }; }, set() { much(200); return true; }, deleteProperty() { much(200); return true; } });
const o = { get x() { return much(300); }, set x(v) { much(300); }, valueOf() { return much(200); }, toString() { much(200); return 'text'; }, [Symbol.toPrimitive]: undefined };
const holds = (i, q, g, w) => {
  const a = { n: i, l: [i, i + 1, 'held' + i] }, t = 'made ' + i + w.y, b = [a, t, { t }]; let s = '';
  s += (q instanceof g) + ' '; s += q.name + ' '; s += ('yes' in q) + ' '; s += w.x + ' '; w.x = b; s += (w * 2) + ' '; s += `${w} `; s += (w > 3) + ' '; s += (w == 'text') + ' ';
  q.z = a; delete q.z; s += Object.keys(q).join() + ' '; for (const k in q) s += k; const { m, ...rest } = q; s += m + Object.keys(rest).join();
  return s + '|' + a.l.join() + '|' + t + '|' + b[2].t + '|' + b[0].n;
};
class A { #v = []; get v() { much(300); return this.#v; } add(x) { const k = { x }; this.v.push(k); return k.x + this.v.length; } }
let last; const own = new A(); for (let i = 0; i < 12; i++) { last = holds(i, p, f, o); if (i % 4 === 0) console.log(last, own.add('new ' + i)); }
const adds = (w, n) => { let s = 0; const kept = []; for (let i = 0; i < n; i++) { const k = { i }; s += w.x + i; s -= -w; kept.push(k); } return s + ' ' + kept.map(k => k.i).join(); };
console.log(adds(o, 9), adds({ x: 1, valueOf: () => 2 }, 3));
console.log([3, 1, 2].map(i => ({ toString: () => { much(100); return 'n' + i; } })).sort().join('-'), [o, o].join('+'), Math.max(o, 1), String(o), [1, 2, 3].includes(o), JSON.stringify({ a: o, toJSON: undefined, get b() { return much(100) + 'b'; } }));
