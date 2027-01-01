// Random steps: a Map or Set beside a plain list of pairs that does the same slowly. Several iterators are under way in both at the same time.
let seed = 20261228;
const rnd = (n) => { seed = (Math.imul(seed, 1103515245) + 12345) & 0x7fffffff; return (seed >>> 8) % n; };
let sum = 0, bad = 0, steps = 0;
const note = (what, a, b) => { if (a !== b && !(a !== a && b !== b)) { if (bad++ < 5) console.log("differs", steps, what, String(a), String(b)); } };
const add = (x) => { sum = (Math.imul(sum, 31) + x) | 0; };

const objects = [], symbols = [], long = "abcdefghijklmnopqrstuvwxyz".repeat(40), wide = "äöü€漢字".repeat(60);
for (let i = 0; i < 60; i++) { objects.push({ i }); symbols.push(Symbol("s" + i)); }
const key = (many) => {
	const i = rnd(many);
	switch (rnd(14)) {
		case 0: return i;
		case 1: return -i;                              // also -0
		case 2: return i + 0.5;
		case 3: return 2 ** 31 + i;
		case 4: return i % 7 === 0 ? NaN : i % 7 === 1 ? undefined : i % 7 === 2 ? null : i % 7 === 3 ? true : i % 7 === 4 ? false : i % 7 === 5 ? Infinity : "";
		case 5: return "k" + i;                         // the same text, but a new one each time
		case 6: return "a longer key with a number at its end, " + i;
		case 7: return long.slice(i % 26, i % 26 + 30 + i % 5);       // pieces of another text
		case 8: return wide.slice(i % 6, i % 6 + 3 + i % 40);
		case 9: return BigInt(i) - 5n;
		case 10: return BigInt(i) * 123456789012345678901234567890n;
		case 11: return symbols[i % 60];
		case 12: return objects[i % 60];
		default: return String.fromCharCode(65 + i % 26, 97 + i % 26) + (i % 3 ? "" : "\u0000".repeat(i % 9));
	}
};
const same = (a, b) => a === b || (a !== a && b !== b);

// The slow one: a list of [key, value], and a hole is null. Nothing is ever taken out of the list, so a place in it stays right.
class Slow {
	constructor() { this.all = []; }
	at(k) { for (let i = 0; i < this.all.length; i++) if (this.all[i] !== null && same(this.all[i][0], k)) return i; return -1; }
	set(k, v) { const i = this.at(k); if (i >= 0) this.all[i][1] = v; else this.all.push([Object.is(k, -0) ? 0 : k, v]); }
	get(k) { const i = this.at(k); return i < 0 ? undefined : this.all[i][1]; }
	delete(k) { const i = this.at(k); if (i < 0) return false; this.all[i] = null; return true; }
	clear() { for (let i = 0; i < this.all.length; i++) this.all[i] = null; }
	get size() { let n = 0; for (const e of this.all) n += e !== null ? 1 : 0; return n; }
}
const step = (w) => { while (w.at < w.of.all.length) { const e = w.of.all[w.at++]; if (e !== null) return e; } w.at = Infinity; return null; };

const run = (isMap, many, count) => {
	let t = isMap ? new Map() : new Set(), s = new Slow(), walks = [];
	for (let j = 0; j < count; j++) {
		steps++;
		const what = rnd(100), k = key(many);
		if (what < 40) {
			const v = isMap ? j : Object.is(k, -0) ? 0 : k;
			note("same one", isMap ? t.set(k, v) : t.add(k), t);
			if (isMap || s.at(k) < 0) s.set(k, v);
		} else if (what < 55) note("get", isMap ? t.get(k) : t.has(k), isMap ? s.get(k) : s.at(k) >= 0);
		else if (what < 60) note("has", t.has(k), s.at(k) >= 0);
		else if (what < 78) note("delete", t.delete(k), s.delete(k));
		else if (what < 79) { if (rnd(6) === 0) { note("clear", t.clear(), undefined); s.clear(); } }
		else if (what < 83) { if (walks.length < 6) { const how = rnd(3); walks.push({ of: s, at: 0, how, it: how === 0 ? t.keys() : how === 1 ? t.values() : t.entries() }); } }
		else if (what < 97) {
			if (walks.length) {
				const w = walks[rnd(walks.length)], r = w.it.next(), e = step(w);
				note("done", r.done, e === null);
				if (e !== null && !r.done) {
					if (w.how === 2) { note("key", r.value[0], e[0]); note("value", r.value[1], e[1]); }
					else note("thing", r.value, e[w.how]);
				}
				if (r.done && rnd(3) === 0) walks.splice(walks.indexOf(w), 1);
			}
		} else if (what === 97) {                       // takes the oldest out, as a cache does
			for (const x of t.keys()) { note("oldest", t.delete(x), true); s.delete(x); break; }
		} else if (what === 98 && s.all.length < 3000) {
			let n = 0; const l = s.all.filter((e) => e !== null);
			t.forEach((v, k, me) => { const e = l[n++]; note("each", k, e[0]); note("each value", v, e[1]); note("me", me, t); });
			note("how many", n, l.length);
		} else if (what === 99) {                       // a copy goes on in its place
			t = isMap ? new Map(t) : new Set(t); const c = new Slow(); c.all = s.all.filter((e) => e !== null).map((e) => [e[0], e[1]]); s = c;
		}
		if (j % 16 === 0) { note("size", t.size, s.size); add(t.size); }
		if (s.all.length > 4000) { const l = s.all, c = l.filter((e) => e !== null); for (const w of walks) if (w.of === s && w.at !== Infinity) { let k = 0; for (let i = 0; i < w.at; i++) k += l[i] !== null ? 1 : 0; w.at = k; } s.all = c; }
	}
	const l = [...t], c = s.all.filter((e) => e !== null);
	note("length", l.length, c.length);
	l.forEach((x, i) => { note("at the end", isMap ? x[0] : x, c[i][0]); if (isMap) note("its value", x[1], c[i][1]); add(typeof x === "number" ? x | 0 : i); });
};
for (const many of [3, 12, 40, 400]) for (const isMap of [true, false]) run(isMap, many, many > 100 ? 8000 : 4000);
console.log(steps, "steps, sum", sum, bad === 0 ? "all the same" : bad + " differ");
