// Getters that compiled code calls for objects whose kind it does not know: what they give, throw, change and collect.
const lazy = {}, box = { n: 0 }; let made = 0;
Object.defineProperty(lazy, 'part', { get() { made++; return { id: made, list: [made, 'x'] } }, enumerable: true, configurable: true });
Object.defineProperty(lazy, 'count', { get: () => box.n++, enumerable: true, configurable: true });
Object.defineProperty(lazy, 'sorts', { get() { return box.n % 4 === 0 ? 'text' : box.n % 4 === 1 ? null : box.n % 4 === 2 ? { deep: box.n } : box.n }, configurable: true });
Object.defineProperty(lazy, 'throws', { get() { if (box.n % 5 === 0) throw new RangeError('five ' + box.n); return box.n }, configurable: true });
Object.defineProperty(lazy, 'nothing', { set(x) { box.n = x }, configurable: true }); Object.defineProperty(lazy, 'me', { get() { return this === lazy }, configurable: true });
const mod = { inner: { get value() { return made }, plain: 7 } }, access = function (key) { return this[key] }; for (const k of ['value', 'plain']) Object.defineProperty(lazy, 'b_' + k, { get: access.bind(mod.inner, k), enumerable: true, configurable: true });
class Own { constructor(v) { const that = this; let { props } = { props: { v } }; this.busy = false; this.log = []; Object.defineProperty(this, 'props', { get() { if (that.busy) throw new Error('busy'); return props }, set(x) { props = x } }) } sum() { let s = 0; for (let i = 0; i < 3; i++) s += this.props.v; return s } }
class Sub extends Own { get twice() { return this.props.v * 2 } }
const all = [lazy, new Own(3), new Sub(4), { props: { v: 9 }, part: { id: 1, list: [] } }];
const props = x => x.props, part = x => x.part, twice = x => x.twice; let sum = 0;
for (let i = 0; i < 2000; i++) {
  const x = all[i & 3], p = props(x); if (p) sum += p.v; const q = part(x); if (q) sum += q.id + q.list.length; const t = twice(x); if (t) sum += t;
  sum += lazy.count; const s = lazy.sorts; sum += s === null ? 1 : typeof s === 'string' ? s.length : typeof s === 'object' ? s.deep % 7 : 2;
  try { sum += lazy.throws % 3 } catch (e) { sum += e.message.length } if (lazy.nothing !== undefined || !lazy.me) sum += 1e9; sum += lazy.b_value % 11 + lazy.b_plain;
  if (x.sum) sum += x.sum(); if (i % 97 === 0) all[1 + i % 2].props = { v: i };
}
console.log(sum, made, box.n);
const o = all[1]; o.busy = true; for (const f of [() => props(o), () => o.sum(), () => props(all[2]).v]) try { console.log(f()) } catch (e) { console.log(e.message) } o.busy = false;
let depth = 0; const loop = { get next() { depth++; return loop.next } }; try { loop.next } catch (e) { console.log(e.constructor.name, depth > 100) }
Object.defineProperty(lazy, 'part', { value: 5 }); console.log(part(lazy), lazy.b_plain); mod.inner.plain = 8; delete mod.inner.value; console.log(lazy.b_plain, lazy.b_value);
const big = { get heap() { const l = []; for (let i = 0; i < 2000; i++) l.push({ i, s: 'n' + i }); return l } }; let keep = 0; for (let i = 0; i < 300; i++) { const a = { v: i }, l = big.heap; keep += l.length + a.v + l[i].i } console.log(keep);
