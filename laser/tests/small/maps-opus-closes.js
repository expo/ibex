// A loop over a list, a text or a typed array fails or is left, and in the middle of it the program has put `return` on the prototype of such iterators: that sees an iterator which stands where the loop does.
const log = []; let live = null;
const watch = (over) => { const proto = Object.getPrototypeOf(over[Symbol.iterator]()); live = proto; proto.return = function () { const a = this.next(), b = this.next(); log.push(a.done ? "end" : String(a.value), b.done ? "end" : String(b.value)); return {}; }; };
const run = (name, f) => { log.length = 0; let how; try { const y = f(); how = "gave " + String(y); } catch (e) { how = "threw " + e.message; } if (live) delete live.return; live = null; console.log(name, how, log.join()); };
const lists = { list: () => ["a", "b", "c", "d", "e"], text: () => "ab😺de", typed: () => new Uint8Array([1, 2, 3, 4, 5]), mixed: () => [1, "b", , { toString() { return "o"; } }, 5] };
const bad = () => { throw new Error("bad"); };
for (const [name, make] of Object.entries(lists)) for (const stop of [0, 2, 4]) {
	const at = (f = bad) => { let i = 0; return (x) => { if (i++ === stop) { watch(make()); return f(x); } return x; }; };
	const what = name + " " + stop;
	// Not for lists: there Node says nothing to the iterator when groupBy fails, although JavaScript asks for it
	if (!Array.isArray(make())) { run("Map.groupBy " + what, () => Map.groupBy(make(), at())); run("Object.groupBy " + what, () => Object.groupBy(make(), at())); }
	run("Array.from " + what, () => Array.from(make(), at()));
	const add = Set.prototype.add, go = at(); Set.prototype.add = function (x) { go(x); return add.call(this, x); };
	run("new Set " + what, () => new Set(make())); Set.prototype.add = add;
	const go2 = at(); class T extends Set { add(x) { go2(x); return super.add(x); } } run("extends Set " + what, () => new T(make()));
	const go3 = at(); class W extends WeakSet { add(x) { go3(x); return this; } } run("extends WeakSet " + what, () => new W(make()));
}
for (const stop of [0, 1, 3]) {
	const pairs = (f) => Array.from({ length: 5 }, (_, i) => i === stop ? f(i) : [i, i]);
	const key = () => ({ get 0() { watch([]); throw new Error("key"); } }), value = (i) => ({ 0: i, get 1() { watch([]); throw new Error("value"); } });
	for (const [name, make] of [["Map", (l) => new Map(l)], ["WeakMap", (l) => new WeakMap(l.map((x, i) => i < stop ? [{}, 1] : x))], ["fromEntries", (l) => Object.fromEntries(l)]]) { run(name + " key " + stop, () => make(pairs(key))); run(name + " value " + stop, () => make(pairs(value))); }
}
{ // flatMap: what is gone over inside
	for (const [name, make] of Object.entries(lists)) for (const n of [1, 2, 4]) run("flatMap " + name + " " + n, () => { const h = [7].values().flatMap(() => name === "text" ? Object("ab😺de") : make()); for (let i = 0; i < n; i++) h.next(); watch(make()); h.return(); return "left"; });
	run("both", () => { const h = [7, 8, 9].values().flatMap((x) => [x, x + 0.5, "z"]); h.next(); watch([]); h.return(); return "left"; });
}
{ // to an end by itself, and nothing to hear
	run("ends", () => { const go = (x, i) => { if (i === 1) watch([]); return x; }; return Map.groupBy(["a", "b", "c"], go).size + new Set(["q", "r"]).size; });
	run("own iterator", () => { const it = ["a", "b", "c", "d"].values(); return Map.groupBy(it, (x) => { if (x === "b") { watch([]); throw new Error("bad"); } return x; }); });
	run("map", () => Map.groupBy(new Map([[1, 2], [3, 4], [5, 6], [7, 8]]), ([k]) => { if (k === 3) { watch(new Map()); throw new Error("bad"); } return k; }));
	run("set", () => { let i = 0; return Map.groupBy(new Set([1, 3, 5, 7]), (k) => { if (i++ === 1) { watch(new Set()); throw new Error("bad"); } return k; }); });
}
{ // Promise.all and the others, whose `resolve` the program has
	let i = 0; class P extends Promise { static resolve(x) { if (i++ === 1) { watch([]); throw new Error("resolve"); } return super.resolve(x); } }
	for (const f of ["all", "allSettled", "any", "race"]) { i = 0; log.length = 0; P[f](["a", "b", "c", "d"]).then(() => console.log(f, "well"), (e) => console.log(f, e.message)); console.log("Promise." + f, log.join()); delete live.return; live = null; }
	let j = 0; class Q extends Promise { static resolve(x) { if (j++ === 2) { watch("ab"); throw new Error("resolve"); } return super.resolve(x); } }
	log.length = 0; Q.all("ab😺de").catch(() => 0); console.log("Promise.all of a text", log.join()); delete live.return; live = null;
}
