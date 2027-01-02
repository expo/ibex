// options of inspect of every kind, also where Node takes something strange for a number
{ // Values at the edge
	console.dir({ a: "x".repeat(80) }, { breakLength: NaN });
	console.dir({ a: "x".repeat(80) }, { breakLength: undefined });
	console.dir("abc", { maxStringLength: NaN });
	console.dir("abc", { maxStringLength: undefined });
	console.dir([1, 2, 3], { maxArrayLength: undefined });
	console.dir({ get a() { return 1; } }, { getters: 1 });
	console.dir({ a: 1, b: 2 }, { compact: {} });
}
{ // Big integers
	console.dir({ a: 1 }, { depth: 0n });
	console.dir({ a: 1 }, { breakLength: 10n });
	console.dir({ a: 1 }, { compact: 1n });
}
{ // Each getter is asked once
	let calls = 0;
	console.dir({ get a() { return 1; } }, { get getters() { calls++; return true; } });
	console.log("calls:", calls);
}
{ // What is no number
	console.dir({ a: "x".repeat(80) }, { breakLength: NaN });
	console.dir("abc", { maxStringLength: NaN });
	console.dir([1, 2, 3], { maxArrayLength: NaN });
	console.dir({ a: 1, b: 2 }, { compact: "2" });
	console.dir({ get a() { return 1; } }, { getters: 1 });
}
{ // An inspector of the program gets them as they were given
	const custom = Symbol.for("nodejs.util.inspect.custom");
	console.dir({ [custom](d, o) { return String(o.getters); } }, { customInspect: true, getters: "get" });
	console.dir({ [custom](d, o) { return String(o.getters); } }, { customInspect: true, getters: "set" });
}
{ // The old way: inspect(x, showHidden, depth)
	const custom = Symbol.for("nodejs.util.inspect.custom");
	let ins;
	console.log({ [custom](d, o, i) { ins = i; return ""; } });
	console.log(ins({ a: { b: { c: 1 } } }, false, "1"));
}
{ // The bytes of a buffer are left out only once
	const u = new Uint8Array(new ArrayBuffer(4));
	Object.defineProperty(u, "byteOffset", { value: {}, enumerable: false });
	console.dir(u, { showHidden: true });
}
{ // A buffer without a prototype
	const b = new ArrayBuffer(4);
	const u = new Uint8Array(b);
	Object.setPrototypeOf(b, null);
	console.dir(u, { showHidden: true });
}
{ // `sorted` goes by UTF-16
	const s = new Set([Symbol("\ud900"), Symbol("\u{10000}")]);
	console.dir(s, { sorted: true });
}
{ // A class with a space in its name is no global one
	class OF {
		toString() { return "custom!"; }
		get g() { return 1; }
	}
	Object.defineProperty(OF, "name", { value: "Object Function" });
	console.log("%s", new OF());
	console.dir(new OF(), { showHidden: true });
}
{ // Each option with many values
	const custom = Symbol.for("nodejs.util.inspect.custom"); let inspect; console.log({ [custom](d, o, i) { inspect = i; return "got it"; } });
	const t = (n, f) => { try { console.log(n, f()); } catch (e) { console.log(n, "threw", e.name, e.message); } };
	const values = [[1, , 3], new Set([1, 2]), new Uint8Array(3), new Map([[1, 2]]).entries(), "abcdef", { a: { b: { c: { d: {} } } } }, { get a() { return 1; }, set b(x) {} }, Array.from({ length: 30 }, (_, i) => i), "x".repeat(100), new Map([["x".repeat(50), "y".repeat(50)]]), { [custom](d, o) { return [d, o.depth, o.breakLength, o.compact, o.getters, o.maxArrayLength, o.sorted, o.mine].map(String).join(); } }];
	const odd = [NaN, undefined, null, "2", 2n, 0, -1, 1.5, 20, Infinity, {}, true, false, "get"];
	for (const k of ["depth", "maxArrayLength", "maxStringLength", "breakLength", "compact", "getters", "customInspect"]) for (const v of odd) if (!k.startsWith("max") || v !== 1.5 && v !== -1) if (k !== "compact" || v !== true) values.forEach((x, i) => t([k, String(v), i].join(" "), () => inspect(x, { [k]: v, mine: 5 })));
	for (const a of [[true], [1], [undefined], [{ depth: 0 }, "1"], [false, null], [false, "0"], [false, 1n], [true, {}]]) values.forEach((x, i) => t("old " + i, () => inspect(x, ...a)));
	for (const [n, v] of [true, 1, "x", null, (a, b) => (a < b ? 1 : -1), () => 0, () => NaN, () => "x", () => 1n, () => { throw new RangeError("mine"); }, 0].entries()) for (const x of [{ b: 1, a: 2, c: 3 }, new Set([3, 1, 2]), Object.assign([3, 1], { b: 1, a: 2 }), Object.assign([3, 1], { b: 1 }), new Map([[2, 1], [1, 2]]), {}]) t("sorted " + n, () => inspect(x, { sorted: v }));
}
{ // Options, columns and causes whose names are made at run time
	const custom = Symbol.for("nodejs.util.inspect.custom"); const w = (...a) => a.join("");
	const d = {}; for (const [k, v] of [["dep", "th"], ["show", "Hidden"], ["ot", "her"]]) d[w(k, v)] = 0;
	console.dir({ a: { b: 1 }, [custom](x, o) { return JSON.stringify([o.depth, o.showHidden, o.other, Object.hasOwn(o, "other")]); } }, { ...d, customInspect: true }); const dd = {}; dd[w("customI", "nspect")] = true; dd[w("ot", "her")] = 3; dd[w("dep", "th")] = 1; console.dir({ [custom](x, o) { return JSON.stringify([o.depth, o.other, Object.hasOwn(o, "other")]); } }, dd);
	const r = {}; for (const k of ["a", "b"]) r[w("col", k)] = k; console.table([r, { cola: 1 }], ["cola", w("co", "lb")]); console.table([r, r]); console.table({ r });
	const p = {}; p[w("constr", "uctor")] = class X {}; p[w("x", "y")] = 1; console.log(p); console.dir(p, { showHidden: true }); const e = {}; e[w("sta", "ck")] = 1; e[w("mess", "age")] = "m"; console.log(Object.assign(new Error("q"), { stack: "S" }, e)); console.log(new Error("m", e).cause);
	const o = {}; o[w("tra", "nsfer")] = [new ArrayBuffer(2)]; console.log(structuredClone(1, o), o.transfer[0].byteLength); const m = structuredClone(new Map([[r, r]])); for (const [k, v] of m) console.log(k === v, v.cola, k.colb); const deep = {}; deep[w("i", "n")] = r; console.log(structuredClone(deep).in.colb, structuredClone([deep])[0].in.cola);
}
{ // The order in which they are read, and what is given on
	const custom = Symbol.for("nodejs.util.inspect.custom"); let inspect; console.log({ [custom](d, o, i) { inspect = i; return "got it"; } });
	const log = [], o = {}; for (const k of ["compact", "getters", "other", "depth", "customInspect"]) Object.defineProperty(o, k, { get() { log.push(k); return k === "depth" ? 1 : true; }, enumerable: true });
	console.log(inspect([{ a: 1, b: { c: { d: 1 } } }], o)); console.log(log.join()); log.length = 0; console.dir({ a: { b: { c: 1 } } }, o); console.log(log.join()); log.length = 0; console.dir({ [custom](d, x) { return Object.keys(x).join() + x.other; } }, o); console.log(log.join());
	for (const o of [5, "ab", null, true, [1], () => 1, Symbol("q"), new Proxy({ depth: 0 }, {}), Object.create({ depth: 0 })]) { console.dir({ a: { b: { c: { d: 1 } } } }, o); console.log(inspect({ a: { b: { c: { d: 1 } } } }, o)); }
}
