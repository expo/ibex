// Random sets with sets, beside the same done slowly on lists.
let seed = 4711; const rnd = (n) => { seed = (Math.imul(seed, 1103515245) + 12345) & 0x7fffffff; return (seed >>> 8) % n; };
const things = Array.from({ length: 30 }, (_, i) => ({ i })), big = "0123456789".repeat(30);
const key = (n) => { const i = rnd(n); switch (rnd(7)) { case 0: return i; case 1: return "k" + i; case 2: return things[i % 30]; case 3: return i % 5 ? i + 0.25 : NaN; case 4: return big.slice(i % 10, i % 10 + 20 + i % 50); case 5: return BigInt(i); default: return i % 4 ? -i : i % 8 ? undefined : null; } };
const same = (a, b) => a === b || (a !== a && b !== b), inside = (l, x) => l.some((y) => same(x, y));
let bad = 0, sum = 0; const check = (what, a, b) => { const ok = a instanceof Set ? a.size === b.length && [...a].every((x, i) => same(x, b[i])) : a === b; if (!ok && bad++ < 5) console.log("differs", what, a instanceof Set ? [...a].map(String).join() : a, Array.isArray(b) ? b.map(String).join() : b); sum = (Math.imul(sum, 31) + (a instanceof Set ? a.size : a ? 1 : 0)) | 0; };
const make = (n, count) => { const s = new Set(), l = []; for (let i = 0; i < count; i++) { const k = key(n); if (rnd(4)) { s.add(k); if (!inside(l, k)) l.push(Object.is(k, -0) ? 0 : k); } else { s.delete(k); const j = l.findIndex((x) => same(x, k)); if (j >= 0) l.splice(j, 1); } } return [s, l]; };
for (let i = 0; i < 260; i++) {
	const n = [2, 6, 20, 90][rnd(4)], [a, x] = make(n, rnd(n * 2)), [b, y] = make(n, rnd(n * 2));
	const other = rnd(4) === 0 ? new Map(y.map((k) => [k, 1])) : rnd(4) === 0 ? { size: y.length, has: (k) => inside(y, k), keys: () => y.values() } : b;
	const few = x.length <= y.length;
	check("union", a.union(other), [...x, ...y.filter((k) => !inside(x, k))]);
	check("intersection", a.intersection(other), few ? x.filter((k) => inside(y, k)) : y.filter((k) => inside(x, k)));
	check("difference", a.difference(other), x.filter((k) => !inside(y, k)));
	check("symmetricDifference", a.symmetricDifference(other), [...x.filter((k) => !inside(y, k)), ...y.filter((k) => !inside(x, k))]);
	check("isSubsetOf", a.isSubsetOf(other), x.every((k) => inside(y, k)));
	check("isSupersetOf", a.isSupersetOf(other), y.every((k) => inside(x, k)));
	check("isDisjointFrom", a.isDisjointFrom(other), !x.some((k) => inside(y, k)));
	check("a", a, x); check("b", b, y);
}
console.log(sum, bad);
