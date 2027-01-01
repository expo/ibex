// Maps, Sets and lists that say themselves what is in them: with their own iterator or size, or behind two proxies
{ // The inner proxy gives another element
	const p = new Proxy(new Proxy([1, 2], {
		get(t, k, r) { if (k === "0") return 999; return Reflect.get(t, k, r); },
		getOwnPropertyDescriptor(t, k) { if (k === "0") return { value: 999, enumerable: true, writable: true, configurable: true }; return Reflect.getOwnPropertyDescriptor(t, k); }
	}), {});
	console.log(p);
}
{ // The inner proxy has another name
	const p = new Proxy(new Proxy([1, 2], {
		ownKeys(t) { return ["0", "1", "length", "fake"]; },
		getOwnPropertyDescriptor(t, k) {
			if (k === "fake") return { value: 99, enumerable: true, configurable: true };
			return Reflect.getOwnPropertyDescriptor(t, k);
		}
	}), {});
	console.log(p);
}
{ // Classes of the program
	const t = (n, f) => { try { console.log(n, f()); } catch (e) { console.log(n, "threw", e.name, e.message); } }; const many = Array.from({ length: 150 }, (_, i) => i);
	class Sorted extends Set { *[Symbol.iterator]() { yield* [...super.values()].sort(); } } class Upside extends Map { *[Symbol.iterator]() { yield* [...super.entries()].reverse(); } }
	console.log(new Sorted(["c", "a", "b"]), new Upside([[1, 2], [3, { a: 1 }]]), [new Sorted([2, 1])], { a: new Upside([[1, new Sorted(["z", "y"])]]) }); console.log("%o %O %s", new Sorted([2, 1]), new Sorted([2, 1]), new Upside([[1, 2]]));
	console.table(new Sorted(["c", "a", "b"])); console.table(new Upside([[1, 2], [3, 4]]));
	class Big extends Set { get size() { return 105; } } class None extends Set { get size() { return undefined; } } class Neg extends Set { get size() { return -1; } } class Bg extends Set { get size() { return 5n; } } class Text extends Map { get size() { return "1"; } } class Thr extends Map { get size() { throw new Error("size"); } }
	for (const C of [Big, Neg, Bg, None]) t(C.name, () => { console.log(new C([1, 2, 3])); return ""; }); t("text", () => { console.log(new Text([[1, 2], [3, 4]])); return ""; }); t("throws", () => { console.log(new Thr([[1, 2], [3, 4]])); return ""; }); t("none", () => { console.log(new None(many)); return ""; });
	for (const f of [undefined, null, 5, () => 5, () => ({}), () => ({ next: 5 }), () => ({ next: () => 5 }), () => ({ next: () => ({ done: true }) }), function* () { yield 5; }, function* () { yield { 0: "k", 1: "v", get x() { return 1; } }; }, () => [[1, 2]][Symbol.iterator]()]) for (const c of [new Set([1]), new Map([[1, 2]])]) { c[Symbol.iterator] = f; t(String(f && f.length), () => { console.log(c); return ""; }); }
	{ const log = []; const s = new Set(many); s[Symbol.iterator] = () => ({ n: 0, next() { log.push("n"); return { value: this.n++, done: false }; }, return() { log.push("r"); return {}; } }); console.dir(s, { maxArrayLength: 2 }); console.log(log.join("")); }
	console.log(Object.setPrototypeOf(new Set(many), null)); console.log(Object.setPrototypeOf(new Map(many.map((x) => [x, x])), null)); console.dir(Object.setPrototypeOf(new Set([1, 2, 3]), null), { maxArrayLength: 1 });
	for (const f of [() => Object.setPrototypeOf(new Set([1, 2]), Object.prototype), () => Object.setPrototypeOf(new Map([[1, 2]]), { [Symbol.iterator]: 1 > 2 }), () => Object.setPrototypeOf(new Set([1, 2]), Array.prototype), () => Object.setPrototypeOf(new Map([[1, 2]]), Set.prototype)]) t("strange", () => { console.log(f()); return ""; });
	{ const was = Set.prototype[Symbol.iterator]; Set.prototype[Symbol.iterator] = function* () { yield "replaced"; }; console.log(new Set([1, 2])); Set.prototype[Symbol.iterator] = was; console.log(new Set([1, 2])); }
	{ const s = new Set([1]); s.add({ get a() { return 1; } }); const m = new Map([[1, s]]); m.set({ [Symbol.for("nodejs.util.inspect.custom")]() { m.set(5, 6); m.set(7, 8); return "grows"; } }, 1); m.set(9, 10); console.log(m); }
}
{ // Lists behind two proxies
	const t = (n, f) => { try { console.log(n); console.log(f()); } catch (e) { console.log("threw", e.name, e.message); } };
	const wrap = (x, log) => new Proxy(new Proxy(x, log ? new Proxy({}, { get(_, trap) { return (t, k, ...r) => { log.push(trap + (typeof k === "string" || typeof k === "symbol" ? ":" + String(k) : "")); return Reflect[trap](t, k, ...r); }; } }) : {}), {});
	const vals = { list: [1, 2], gaps: [1, , 3], extra: Object.assign([1], { x: 1 }), obj: { a: 1 }, map: new Map([[1, 2]]), set: new Set([1]), date: new Date(0), re: /x/, err: Object.defineProperty(new Error("m"), "stack", { value: "ST" }), fn: function foo() {}, u8: new Uint8Array(2), ab: new ArrayBuffer(2), num: Object(5), str: Object("ab"), nul: Object.create(null), sub: new (class Sub extends Array {})(3).fill(1), k: new (class K { z = 1 })(), circ: [] }; vals.circ.push(vals.circ);
	for (const n in vals) t(n, () => wrap(vals[n])); for (const n in vals) t("in " + n, () => [wrap(vals[n])]);
	t("three", () => new Proxy(new Proxy(new Proxy([1, { a: 1 }], {}), {}), {})); t("len", () => new Proxy(new Proxy([1, 2, 3], { get(t, k) { return k === "length" ? 2 : t[k]; } }), {})); t("own", () => new Proxy(new Proxy([1, 2, 3], { getOwnPropertyDescriptor(t, k) { return k === "1" ? undefined : Reflect.getOwnPropertyDescriptor(t, k); } }), {}));
	{ const l = Array.from({ length: 30 }, (_, i) => i * 3); t("many", () => wrap(l)); t("many most", () => new Proxy(new Proxy(Array.from({ length: 130 }, (_, i) => ({ i })), {}), {})); const g = [1, , , 4, , 6]; g.length = 9; g.x = 1; g[Symbol("q")] = 2; t("g", () => wrap(g)); console.dir(wrap(g), { maxArrayLength: 2 }); console.dir(wrap(g), { maxArrayLength: 3 }); console.dir(wrap(g), { showHidden: true }); console.dir(wrap(l), { maxArrayLength: 3 }); console.dir(wrap([]), { depth: 0 }); console.dir([wrap([1])], { depth: 0 }); t("get", () => wrap(Object.defineProperty([1], "0", { get() { return 5; } }))); console.dir(wrap(l), { maxArrayLength: NaN }); console.dir(wrap([{ get a() { return 1; } }]), { getters: true }); t("none", () => wrap(Object.setPrototypeOf([1], null))); }
	console.log(new Proxy(new Proxy([], { getPrototypeOf() { return { a: 1 }; } }), {})); console.table(new Proxy(new Proxy([[1, 2], { a: 1 }], {}), {}));
}
