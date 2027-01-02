'use strict';
// A buffer with several views is given away in the middle of each sort of operation that can run code of the program. All of them lose it at once, wherever they are held.
const out = [], show = x => typeof x === 'object' && x !== null ? x.constructor.name + (x.length ?? x.byteLength) : String(x);
const kinds = [Uint8Array, Int16Array, Float64Array, BigInt64Array], holder = { a: null, deep: { m: new Map(), w: new WeakMap(), s: [] } };
function views(K, n) {
  const b = new ArrayBuffer(64), one = new K(b), two = new K(b, 8, 2), three = new DataView(b, 8), part = one.subarray(1, 3), key = {};
  one.fill(K === BigInt64Array ? 7n : 7); holder.a = two; holder.deep.m.set('x', three); holder.deep.w.set(key, part); holder.deep.s = [n, [one.subarray(2)]];
  return { b, one, two, three, part, key };
}
const size = v => { try { return v.length ?? v.byteLength; } catch (e) { return e.constructor.name; } };
const all = s => [s.b.byteLength, s.b.detached, size(s.one), size(s.two), size(s.three), size(s.part), size(holder.a), size(holder.deep.m.get('x')), size(holder.deep.w.get(s.key)), size(holder.deep.s[1][0])].join();
const gives = (s, x) => ({ valueOf() { s.to = s.b.detached ? null : s.b.transfer(); return x; }, toString() { s.b.detached || s.b.transfer(); return 'k'; }, get g() { s.b.detached || s.b.transfer(); return x; }, set g(y) { s.b.detached || s.b.transfer(); }, [Symbol.iterator]: function* () { s.b.detached || s.b.transfer(); yield x; yield x; } });
const proxied = (s, x) => new Proxy({}, { get() { s.b.detached || s.b.transfer(); return x; }, set() { s.b.detached || s.b.transfer(); return true; }, has() { s.b.detached || s.b.transfer(); return true; }, deleteProperty() { s.b.detached || s.b.transfer(); return true; } });
const ways = {
  store: (s, o, x) => { s.one[1] = o(x); return s.one[1]; }, storeFar: (s, o, x) => { s.one[100] = o(x); return s.one[100]; }, add: (s, o) => o(1) + 1, sub: (s, o) => o(5) - 1, less: (s, o) => o(5) < 6, same: (s, o) => o(5) == 5,
  neg: (s, o) => -o(5), not: (s, o) => ~o(5), text: (s, o) => `${o(5)}`, key: (s, o) => ({ k: 9 })[o(1)], setKey: (s, o) => { const t = {}; t[o(1)] = 3; return t.k; }, get: (s, o) => o(5).g, set: (s, o) => { o(5).g = 1; return 2; },
  inc: (s, o) => { let v = o(5); v++; return v; }, spread: (s, o) => [...o(4)].length, take: (s, o) => { const [a, b] = o(4); return a + b; }, loop: (s, o) => { let n = 0; for (const x of o(4)) n += x; return n; },
  proxyGet: (s, o) => proxied(s, 3).any, proxyAt: (s, o) => proxied(s, 3)[1], proxySet: (s, o) => { proxied(s, 3).any = 1; return 1; }, proxyHas: (s, o) => 'q' in proxied(s, 3), proxyDelete: (s, o) => delete proxied(s, 3).q,
  held: (s, o) => { const v = s.one, w = s.two; const x = v.length + o(1) + v.length + w.length; return x; }, made: (s, o) => { const v = new Uint8Array(s.b, 4, 4), x = o(1) * 2; return x + v.length; },
  twice: (s, o) => { const t = views(Uint8Array, 1), p = { valueOf() { t.b.transfer(); return 1; } }; const x = o(1) + 1; return x + (p + 1) + t.one.length + t.two.length; },
};
for (let turn = 0; turn < 3; turn++) for (const K of kinds) for (const w in ways) {
  const s = views(K, turn), big = K === BigInt64Array && w.startsWith('store'); let said;
  try { said = show(ways[w](s, x => gives(s, big ? BigInt(x) : x), 9)); } catch (e) { said = e.constructor.name; }
  out.push(`${turn} ${K.name} ${w} ${said} ${all(s)} ${s.to ? new Uint8Array(s.to)[0] : ''}`);
}
console.log(out.join('\n'));
