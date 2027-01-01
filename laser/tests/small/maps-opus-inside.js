// Random changes to maps and sets from inside of everything that calls the program: size, valueOf, has, keys, next, return, generators, getters for set and add, forEach, groupBy.
let seed = 90210; const rnd = (n) => { seed = (Math.imul(seed, 1103515245) + 12345) & 0x7fffffff; return (seed >>> 8) % n; };
const things = Array.from({ length: 12 }, (_, i) => ({ i }));
const key = () => { const i = rnd(24); switch (rnd(5)) { case 0: return "k" + i; case 1: return things[i % 12]; case 2: return i % 4 ? i / 2 : -0; case 3: return BigInt(i); default: return i; } };
const name = (x) => typeof x === "object" && x ? (x instanceof Set || x instanceof Map ? "<" + [...x].map(name).join(" ") + ">" : Array.isArray(x) ? "[" + x.map(name).join() + "]" : "o" + x.i) : typeof x === "bigint" ? x + "n" : Object.is(x, -0) ? "-0" : typeof x === "string" ? "'" + x : String(x);
let log = "", all = 0, budget = 0; const note = (...x) => { const t = x.map(name).join(":"); log += t + ";"; for (let i = 0; i < t.length; i++) all = (Math.imul(all, 31) + t.charCodeAt(i)) | 0; };
let live = [];                                               // what can be changed at any time
const meddle = () => {
	if (budget <= 0) return; budget--;
	const t = live[rnd(live.length)], isMap = t instanceof Map;
	switch (rnd(12)) {
		case 0: t.clear(); break;
		case 1: case 2: case 3: { const l = [...t.keys()]; if (l.length) t.delete(l[rnd(l.length)]); break; }
		case 4: { const l = [...t.keys()]; for (const k of l) if (rnd(3)) t.delete(k); break; }
		case 5: for (let i = 0; i < 20; i++) isMap ? Map.prototype.set.call(t, key(), i) : Set.prototype.add.call(t, key()); break;
		case 6: { const k = t.keys().next().value; if (t.delete(k)) isMap ? Map.prototype.set.call(t, k, "again") : Set.prototype.add.call(t, k); break; }
		case 7: case 8: break;
		default: { const k = key(); isMap ? Map.prototype.set.call(t, k, budget) : Set.prototype.add.call(t, k); }
	}
};
const some = (C, n) => { const t = new C(); for (let i = 0; i < n; i++) C === Map ? t.set(key(), i) : t.add(key()); return t; };
const steps = (list, wrap) => { let i = 0; return { next() { meddle(); if (i >= list.length) return { done: true, value: "no" }; if (rnd(60) === 0) throw new Error("next"); return { done: false, value: wrap ? wrap(list[i++]) : list[i++] }; }, return() { note("return"); meddle(); return {}; }, [Symbol.iterator]() { meddle(); return this; } }; };
const like = (s) => ({ get size() { meddle(); return { valueOf() { meddle(); return rnd(9) ? s.size : Infinity; } }; }, get has() { meddle(); return (k) => { meddle(); return rnd(80) ? s.has(k) : 0; }; }, get keys() { meddle(); return () => { meddle(); return rnd(3) ? steps([...s]) : s.keys(); }; } });
const lazily = function* (list) { try { for (const x of list) { meddle(); yield x; } } finally { note("shut"); } };
const pair = (k) => { switch (rnd(4)) { case 0: return [k, rnd(9)]; case 1: return { get 0() { meddle(); return k; }, get 1() { meddle(); return "v"; } }; case 2: return { 0: k, 1: 5 }; default: return rnd(40) ? [k] : 7; } };
class M extends Map { get set() { live.push(this); meddle(); return Map.prototype.set; } } class S extends Set { get add() { live.push(this); meddle(); return Set.prototype.add; } }
class M2 extends Map { set(k, v) { meddle(); return super.set(k, v); } } class S2 extends Set { add(k) { live[2] = this; meddle(); return super.add(k); } }
const methods = ["union", "intersection", "difference", "symmetricDifference", "isSubsetOf", "isSupersetOf", "isDisjointFrom"];
const round = (r) => {
	const a = some(Set, rnd(30)), b = some(Set, rnd(30)), m = some(Map, rnd(30)); live = [a, b, m]; budget = 3 + rnd(12); const kind = rnd(6), n = rnd(4); let y;
	try {
		if (kind < 2) { const f = methods[rnd(7)]; note(f); y = a[f](n === 0 ? like(a) : n === 1 ? like(m) : like(b)); }
		else if (kind === 2) y = new [M, S, M2, S2][n](n % 2 ? [steps([...b]), lazily([...b]), b, b.values(), m.keys()][rnd(5)] : [steps([...b], pair), lazily([...b].map(pair)), m, m.entries(), [...m]][rnd(5)]);
		else if (kind === 3) { let i = 0; y = Map.groupBy([steps([...b]), lazily([...b]), b, m.keys(), [...b]][rnd(5)], (x, j) => { note(x, j); meddle(); return rnd(50) ? [x, j % 3, "g" + j % 4, -0][i++ % 4] : live; }); }
		else if (kind === 4) { const t = n < 2 ? a : m; t.forEach(function (v, k, o) { note(v, k, o === t, this === live); meddle(); if (rnd(8) === 0) live[rnd(2)].forEach((x) => { note(x); if (rnd(3) === 0) meddle(); }); }, live); y = t; }
		else { const its = [a.values(), a.entries(), m.entries(), m.keys(), m.values()]; for (let i = 0; i < 60; i++) { const x = its[rnd(5)].next(); note(x.done, x.value); if (rnd(3) === 0) meddle(); if (rnd(12) === 0) budget++; } y = new Set(its[rnd(2)]); }
		note("gives", y, y.size ?? "");
	} catch (e) { note(e.name, kind === 2 ? "" : e.message); }
	for (const t of live) note(t, t.size);
};
for (let r = 0; r < 1500; r++) { log = ""; round(r); if (r < 6) console.log(r, log); if (r % 50 === 49) console.log(r, all); }
