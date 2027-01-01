// Weak tables that lead to each other: what can be reached through values of others stays, whatever the order in which they were made, and what only leads to itself goes.
const make = (i) => ({ i, pad: [i, i + 1, i + 2] });
const junk = () => { let n = 0; for (let i = 0; i < 40; i++) n += [i, { i }, "t" + i].length; return n; };
// A long chain: each key is only in the value of the one before, half of them in another table, from the end to the start.
const ways = [new WeakMap(), new WeakMap(), new WeakMap()], first = make(0);
// All of it is made in functions: what stands in a block at the top can stay in a register, and then more is held than it looks.
(function () { const all = [first]; for (let i = 1; i < 600; i++) all.push(make(i)); for (let i = 598; i >= 0; i--) ways[i * 7 % 3].set(all[i], i % 2 ? all[i + 1] : { next: all[i + 1] }); })();
junk(); (function (n) { const l = []; for (let i = 0; i < n; i++) l.push([{ i }, "t" + i]); })(300);
{ let at = first, n = 0, sum = 0; while (at) { sum += at.i + at.pad[2]; n++; const x = ways[at.i * 7 % 3].get(at); at = x && (x.next ?? x); if (n % 50 === 0) junk(); } console.log(n, sum); }
// The table itself is only in the value of another one, whose key is in the value of the first.
const root = { name: "root" }, outer = new WeakMap();
(function () { const inner = new WeakMap(), k1 = { name: "k1" }, k2 = { name: "k2" }; outer.set(root, { inner, k1 }); inner.set(k1, { back: outer, k2 }); inner.set(k2, "the end"); outer.set(k2, inner); })();
junk();
{ const { inner, k1 } = outer.get(root), { back, k2 } = inner.get(k1); console.log(back === outer, inner.get(k2), outer.get(k2) === inner, outer.has({}), k1.name, k2.name); }
// Circles that nothing leads to, each with much in them. There is no room for all of them.
const keep = new WeakMap(), held = [];
for (let i = 0; i < 400; i++) { const a = {}, b = {}, wa = new WeakMap(), wb = new WeakMap(); a.big = "b".repeat(300000) + i; wa.set(b, wb); wb.set(a, wa); wa.set(a, b); wb.set(b, a); a.b = b; b.a = a; keep.set(a, a); keep.set(b, wa); if (i % 100 === 7) { a.big = "small" + i; held.push(a); } }
console.log(held.map((a) => keep.get(a) === a && a.big + (keep.get(a.b).get(a) === a.b && a.b.a === a)).join(" "));
// Sets, references, a registry, and symbols as keys.
const set = new WeakSet(), refs = [], registry = new FinalizationRegistry(() => {}), names = new WeakMap();
for (let i = 0; i < 200; i++) { const x = make(i); set.add(x); registry.register(x, i, x); if (i % 40 === 3) refs.push([x, new WeakRef(x)]); }
junk();
console.log(refs.every(([x, r]) => set.has(x) && r.deref() === x), refs.length, refs.map(([x]) => registry.unregister(x)).join(), registry.unregister(refs[0][0]));
{ const s = Symbol("s"), t = Symbol("t"); names.set(s, t); names.set(t, { s }); junk(); console.log(names.get(names.get(s)).s === s, names.has(t), names.delete(s), names.has(s)); try { names.set(Symbol.for("shared"), 1); } catch (e) { console.log(e.name); } }
// Taken out and put in again while it is large, with keys that stay in turn.
const m = new WeakMap(), some = Array.from({ length: 300 }, (_, i) => make(i));
for (let r = 0; r < 8; r++) { for (let i = 0; i < 300; i++) if ((i + r) % 3) m.set(some[i], { r, i, to: some[(i + 1) % 300] }); else m.delete(some[i]); for (let i = 0; i < 100; i++) m.set({}, make(i)); }
{ let n = 0, sum = 0; for (const x of some) { const y = m.get(x); if (y) { n++; sum += y.r * y.i + y.to.i; } } console.log(n, sum); }
// Private names and closures as values, and the key in its own value.
class P { #x; constructor(x) { this.#x = x; } static of(p) { return p.#x; } }
const own = new WeakMap(), ps = []; for (let i = 0; i < 100; i++) { const q = new P({ i }); own.set(q, { q, f: () => P.of(q).i }); if (i % 9 === 0) ps.push(q); } junk(); console.log(ps.map((q) => own.get(q).f() + (own.get(q).q === q ? "" : "?")).join(" "));
