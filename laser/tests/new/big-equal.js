// Big integers compared as numbers wherever the program does not say what it compares.
const eq = (x, y) => x === y, ne = (x, y) => x !== y, eq2 = (x, y) => x == y;
const key = o => o.id, sameId = (a, b) => key(a) === key(b);
const kind = x => { switch (x) { case 1n: return 'one'; case 0x10n: return 'sixteen'; case 'a': return 'text'; case 1: return 'number'; default: return 'other' } };
const big = 10n ** 20n, l = [1, 'a', big, 10n ** 20n, 1n, 0x1n, BigInt(1), -1n, 0n, -0n, big + 1n, true, null, undefined, {}, 'a' + '', BigInt('100000000000000000000')];
for (let n = 0; n < 2; n++) for (const f of [eq, ne, eq2]) console.log(l.map(x => l.map(y => +f(x, y)).join('')).join(' '));
console.log(sameId({ id: 2n ** 64n }, { id: 2n ** 64n }), sameId({ id: 2n ** 64n }, { id: 2n ** 65n }), sameId({ id: 'x' }, { id: 'x' }));
console.log([1n, 16n, 2n - 1n, 'a', 1, 2n].map(kind).join());
console.log(l.indexOf(1n), l.includes(10n ** 20n + 1n), l.includes(5n), l.lastIndexOf(1n), new Set(l).size);
const store = { v: 5n }; let hits = 0; for (let i = 0; i < 10; i++) { const w = BigInt(i); if (store.v === w) hits++; if (w !== store.v) hits += 10 } console.log(hits);
