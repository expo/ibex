// What goes over a Map or Set while that changes in every way.
const say = (...x) => console.log(...x);
const fill = (n, f = (i) => i) => { const m = new Map(); for (let i = 0; i < n; i++) m.set(f(i), i); return m; };
{ // taken out before, at and after the place, for small and large ones
	for (const n of [3, 8, 9, 20, 300]) {
		const m = fill(n), out = [];
		for (const [k] of m) { out.push(k); m.delete(k); if (k % 3 === 0) m.delete(k + 1); if (k === 2) m.set("new", 1); }
		say(n, m.size, out.length, out.slice(0, 6).join(), out.at(-1));
	}
}
{ // a queue: the oldest goes, a new one comes. Several at different places
	const m = fill(10), a = m.keys(), b = m.entries(); let sum = 0;
	for (let i = 0; i < 3; i++) a.next();
	for (let i = 10; i < 5000; i++) { const k = m.keys().next().value; m.delete(k); m.set(i, i); sum = (sum * 7 + k) % 1000003; }
	say(m.size, sum, a.next().value, b.next().value.join(), [...m.keys()].join());
}
{ // cleared, and filled again: whoever was in the middle begins again
	for (const n of [4, 8, 9, 100, 1000]) {
		const m = fill(n), a = m.keys(), b = m.values(), c = m.entries();
		for (let i = 0; i < 3; i++) a.next();
		for (let i = 0; i <= n; i++) b.next();              // at its end, and stays there
		m.clear(); m.set("x", 1); m.clear(); m.set("y", 2); m.set("z", 3);
		say(n, a.next().value, a.next().value, a.next().done, b.next().done, c.next().value.join(), m.size);
		m.clear(); say(a.next().done, c.next().done, c.next().done);
	}
}
{ // cleared in the middle of loops
	const m = fill(100); let n = 0; for (const [k] of m) { n++; if (k === 50) { m.clear(); for (let i = 0; i < 5; i++) m.set("n" + i, i); } } say(n, m.size);
	const s = new Set([1, 2, 3]); n = 0; s.forEach((x) => { n++; if (x === 2) s.clear(); if (x === 2 && n < 20) s.add(1).add(2); }); say(n, s.size);
}
{ // grows and shrinks many times while iterators are at different places
	const m = fill(20), its = [], got = []; let next = 20;
	for (let round = 0; round < 12; round++) {
		const it = m.keys(); for (let i = 0; i < round * 3; i++) it.next(); its.push(it);
		for (let i = 0; i < 200; i++) m.set(next, next++);
		let k = 0; for (const x of m.keys()) if (k++ % 10 !== round % 10) m.delete(x);
	}
	for (const it of its) { const r = it.next(); got.push(r.done ? "end" : r.value); let n = 0; while (!it.next().done) n++; got.push(n); }
	say(m.size, got.join());
}
{ // the same one taken out and put in again comes once more at the end
	const m = fill(4); let n = 0, out = ""; for (const [k, v] of m) { out += k + ":" + v + " "; if (n++ < 6) { m.delete(k); m.set(k, v + 10); } } say(out);
	const s = new Set("abc"); out = ""; for (const x of s) { out += x; if (out.length < 12) { s.delete(x); s.add(x); } } say(out);
}
{ // holes: long runs, runs that grow at both ends, and iterators that lie in them
	const m = fill(400), a = m.keys(), b = m.keys(); for (let i = 0; i < 100; i++) a.next(); for (let i = 0; i < 200; i++) b.next();
	const seen = []; for (const [f, t] of [[150, 160], [100, 150], [160, 201], [0, 99], [250, 399]]) { for (let i = f; i < t; i++) m.delete(i); const c = m.keys(); seen.push(c.next().value, c.next().value); }
	say(seen.join(), a.next().value, b.next().value, a.next().value, a.next().value, [...m.keys()].join());
}
{ // forEach that adds, takes out, and starts another one
	const m = fill(5); let out = ""; m.forEach((v, k) => { out += k + " "; if (k < 12) m.set(k + 5, v); if (k % 2) m.delete(k); if (k === 4) m.forEach((v2, k2) => { out += "(" + k2 + ")"; m.delete(6); }); }); say(out);
}
{ // an iterator is one itself, works with everything that takes one, and tells what it is
	const m = fill(6), it = m.entries(); it.next(); say(it[Symbol.iterator]() === it, String(it), [...it].join("|"), it.next().done);
	const [p, , q] = m.keys(); say(p, q, Math.max(...m.values()), Array.from(new Set([3, 3, 1]).entries()).join("|"));
	const i2 = m.values(); for (const x of i2) if (x === 2) break; say(i2.next().value, [...i2].join());
	say(Object.fromEntries(m.entries())[3], new Map(m.entries()).size, new Set(m.keys()).size, [...new Map(it)].length);
}
{ // one that is given to a constructor: what is left of it is taken, and it is at its end
	const m = fill(12), it = m.entries(); it.next(); it.next(); const c = new Map(it); say(c.size, [...c.keys()][0], it.next().done);
	const jt = m.keys(), s = new Set(jt); say(s.size, jt.next().done); m.set("late", 1); say(jt.next().done, s.has("late"));
	const kt = m.values(); for (let i = 0; i < 5; i++) kt.next(); m.delete(6); m.delete(7); say([...new Set(kt)].join());
	const lt = new Set([1, 2]).entries(); say([...new Map(lt)].join("|"), lt.next().done);
}
{ // makes its own copy while that is gone over
	const s = new Set([1, 2, 3]); for (const x of s) { if (x < 3) for (const y of new Set(s)) s.add(x * 10 + y); if (s.size > 40) break; } say([...s].join());
}
{ // numbers of all kinds are keys as they should be
	const m = new Map([[0, "a"], [-0, "b"], [NaN, "c"], [0 / 0, "d"], [1, "e"], ["1", "f"], [1n, "g"], [-1n, "h"], [0n, "i"], [true, "j"], [null, "k"], [undefined, "l"], [2 ** 53, "m"], [-(2 ** 31), "n"], [0.1 + 0.2, "o"], [0.3, "p"]]);
	say(m.size, Object.is([...m.keys()][0], 0), m.get(-0), m.get(NaN), m.get(BigInt("1")), m.get(2n - 3n), m.get(5n - 5n), m.get(2 ** 53), m.get(-2147483648), m.get(0.3), m.get(0.30000000000000004), m.get(), m.has(), m.delete(), m.has(undefined));
	const s = new Set(); s.add(-0); say(Object.is([...s][0], 0), s.has(0)); s.add(NaN).add(NaN); say(s.size);
	const v = new Map([[1, -0]]); say(Object.is(v.get(1), -0));
}
{ // texts: pieces of others, with 16 bits and with 8, and such as only differ far behind
	const base = "x".repeat(100) + "é漢" + "y".repeat(100), m = new Map();
	for (let i = 0; i < 80; i++) m.set(base.slice(i, i + 60), i);
	let hits = 0; for (let i = 0; i < 80; i++) hits += m.get(("x".repeat(100) + "é漢" + "y".repeat(100)).slice(i, i + 60)) === m.get(base.slice(i, i + 60)) ? 1 : 0;
	say(m.size, hits, m.get("x".repeat(60)), m.has("x".repeat(59)), m.has(""), m.set("", "none").get(base.slice(3, 3)));
	const n = new Map(); for (let l = 0; l < 40; l++) { n.set("z".repeat(l), l); n.set("z".repeat(l) + "\0", -l); n.set("漢".repeat(l), l * 100); } let t = 0; for (let l = 0; l < 40; l++) t += n.get("z".repeat(l)) + n.get("z".repeat(l) + "\0") + n.get("漢".repeat(l)); say(n.size, t);
}
