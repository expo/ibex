const WORK = [['known', 0, 300], ...['rot', 'rot-odd', 'scale', 'scale-odd', 'named', 'named-odd', 'flag', 'flag-odd', 'part', 'rest', 'twice', 'kept', 'step'].map(k => [k, 0, 400]), ['known', 0, 300], ['rot', 0, 100]];
// Parameters that had one and the same value in all of the training run, and others only in code that it never came to.
const out = [], say = (...a) => out.push(a.map(x => typeof x === 'bigint' ? x + 'n' : Object.is(x, -0) ? '-0' : String(x)).join(' ')), tried = f => { try { return f() } catch (e) { return e.constructor.name } };
const rot = (h, l, s) => (h << s) | (l >>> (32 - s));
const big = (h, l, s) => s > 32 ? rot(l, h, s - 32) : rot(h, l, s);
function scale(x, by) { return x * by + by }
function named(x, how) { return how === 'plain' ? x : how + x }
function flag(x, on) { return on ? x + 1 : x - 1 }
function part(x, from) { return x.slice(from).length + from }
function rest(x, n = 1, ...more) { return x + n + more.length }
function twice(x, n) { if (n <= 0) return x; return twice(x + n, n - 1) }
function kept(x, n) { return () => x + n }
class Step { constructor(by) { this.by = by; this.at = 0 } go(n) { this.at += this.by * n; return this.at } }
const table = [1, 2, 31, 32, 33, 62, 63, 64, 0, -1, 2.5, 2 ** 40];
function known(k, i) { let r = 0; r ^= big(i, i + 1, 1); r += scale(i, 2); r += named(i, 'plain'); r += flag(i, true); r += part('abc', 1); r += rest(i, 3); r += twice(i, 1); r += kept(i, 1)(); r += new Step(2).go(1); return r }
function other(k, i) {
  const t = table[i % table.length];
  switch (k) {
    case 'rot': return big(i * 7919, i ^ 0x55555555, t);
    case 'rot-odd': return [big(i, 5, '3'), big(i, 5, undefined), big(i, 5, null), big(i, 5, NaN), big(i, 5, -0), tried(() => big(i, 5, 3n)), big(i, 5, true)].join();
    case 'scale': return scale(i, t);
    case 'scale-odd': return [scale(i, '4'), scale(i), scale(i, -0), tried(() => scale(i, 4n)), scale(i, [6]), scale(i, 1e300 * t)].join();
    case 'named': return named(i, i & 1 ? 'x' + (i % 5) : 'é');
    case 'named-odd': return [named(i, 7), named(i), named(i, null), named(i, ['plain'])].join();
    case 'flag': return flag(i, i % 3 === 0);
    case 'flag-odd': return [flag(i, 0), flag(i, ''), flag(i, 'no'), flag(i), flag(i, [])].join();
    case 'part': return part('abcdefgh', t) + part([1, 2, 3], -t);
    case 'rest': return [rest(i, t), rest(i), rest(i, undefined, 1, 2), rest(i, '9'), rest(i, 1.5, i)].join();
    case 'twice': return twice(i, i % 40);
    case 'kept': return kept(i, t)() + ':' + kept(i, 'text')();
    case 'step': { const s = new Step(t); s.go(2); s.go('3'); return s.go(1) + ':' + new Step('5').go(2) + ':' + new Step().go(1) }
    default: return known(k, i);
  }
}
for (const [k, from, to] of WORK) { let last; for (let i = from; i < to; i++) { last = other(k, i); if (i >= to - 13) say(k, i, last) } }
console.log(out.join('\n'));
