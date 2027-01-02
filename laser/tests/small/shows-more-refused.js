// Node 24.24.0
// what values are called in messages, and names that are no texts
{ // A class whose name is a symbol
	class C {}
	Object.defineProperty(C, "name", { value: Symbol("c") });
	try { console.log(C); } catch (e) { console.log("cls:", e.name, e.message); }
	class Base {}
	Object.defineProperty(Base, "name", { value: Symbol("b") });
	class Sub extends Base {}
	try { console.log(Sub); } catch (e) { console.log("sub:", e.name, e.message); }
}
{ // A function whose name is an object
	const f = function () {};
	Object.defineProperty(f, "name", { value: { a: { b: { c: { d: 1 } } } } });
	console.dir(f, { depth: 0 });
	const f2 = function () {};
	Object.defineProperty(f2, "name", { value: { a: 1 } });
	console.log(f2);
}
{ // A proxy of a revoked proxy
	const inner = Proxy.revocable({}, {});
	const outer = new Proxy(inner.proxy, {});
	inner.revoke();
	try { console.log(outer); } catch (e) { console.log("threw:", e.name, e.message); }
}
{ // Big integers, symbols and strange constructors
	for (const v of [10n ** 35n, Symbol("a".repeat(35)), { constructor: 5 }, { constructor: { get name() { throw new RangeError("nm"); } } }]) {
		try { console.table([1], v); } catch (e) { console.log(e.name, e.message); }
	}
}
{ // Revoked proxies and errors without a prototype
	const r1 = Proxy.revocable({}, {}); r1.revoke();
	const r2 = Proxy.revocable(function foo() {}, {}); r2.revoke();
	for (const v of [r1.proxy, r2.proxy, Object.setPrototypeOf(new Error("hi"), null)]) {
		try { Symbol.keyFor(v); } catch (e) { console.log(e.message); }
	}
}
{ // What a getter for the name throws
	const pf = new Proxy(function f() {}, { get() { throw new RangeError("pfget"); } });
	try { process.stdout.write(pf); } catch (e) { console.log("pf:", e.name, e.message); }
	const pc = { constructor: { get name() { throw new RangeError("nm"); } } };
	try { process.stdout.write(pc); } catch (e) { console.log("pc:", e.name, e.message); }
	const rev = Proxy.revocable(function f() {}, {});
	rev.revoke();
	try { process.stdout.write(rev.proxy); } catch (e) { console.log("revFn:", e.name, e.message); }
}
{ // Long symbols
	try { console.table([1], Symbol("a" + "日".repeat(10))); } catch (e) { console.log(e.name, e.message); }
}
{ // A long name of a class
	class 日日日日日日日日日日日日日日日日日日日日日日日日日日日日日日 {}
	try { Symbol.keyFor(new 日日日日日日日日日日日日日日日日日日日日日日日日日日日日日日()); } catch (e) { console.log(e.name, e.message); }
}
{ // An object's own `constructor` says nothing about its class
	const a = Object.create(null);
	a.constructor = class MyC {};
	console.log(a);
}
{ // Each function with each kind of value
	const gone = () => { const q = Proxy.revocable({}, {}); q.revoke(); return q.proxy; }, err = (m, n) => Object.assign(new Error(m), n === undefined ? {} : { name: n }); class K {}
	const values = { undefined, null: null, true: true, five: 5, neg0: -0, big: 5n, text: "ab", quote: "it's", both: `a'b"c`, nl: "a\nb", wide: "日".repeat(30), long: "x".repeat(40), long28: "y".repeat(28), long29: "y".repeat(29), emoji: "👍".repeat(20), sym: Symbol("s"), nameless: Symbol(), obj: {}, none: Object.create(null), arr: [1, 2], arrn: Object.setPrototypeOf([1], null), k: new K, map: new Map, date: new Date(0), re: /a/g, err: err("m"), errq: err("m", "Q"), err5: err("m", 5), errm: err("", "Q"), num: Object(5), str: Object("ab"), prox: new Proxy({}, {}), pa: new Proxy([], {}), pp: new Proxy(gone(), {}), over: Object.create(gone()), u8: new Uint8Array(2), ctor: { constructor: { name: "Zed" } }, ctorn: { constructor: { name: "" } }, ctor5: { constructor: { name: 5 } }, tag: { [Symbol.toStringTag]: "Tag" }, args: (function () { return arguments; })(1), rev: gone() };
	const asks = { exit: (v) => process.exit(v), write: (v) => (typeof v === "string" || v instanceof Uint8Array ? "fine" : process.stdout.write(v)), time: (v) => { process.hrtime(v); return "fine"; }, table: (v) => { console.table([], v); return "fine"; }, keyFor: (v) => String(Symbol.keyFor(v)), given: (v) => { structuredClone(1, { transfer: [v] }); return "fine"; }, how: (v) => { structuredClone(1, v); return "fine"; } };
	for (const a in asks) for (const v in values) { if (a === "exit" && ["undefined", "null", "five", "neg0"].includes(v)) continue; let s; try { s = asks[a](values[v]); } catch (e) { s = e.name + ": " + e.message; } console.log(a, v, s); }
}
// What an object says about its constructor can be anything
for (const c of [5, "text", null, undefined, 0, "", Symbol("s"), 5n, {}, { name: "Mine" }, { name: "" }, { name: 5 }, { name: ["x"] }, { get name() { return "Got"; } }, class Real {}, Object.create({ name: "Far" })]) {
  try { process.stdout.write({ constructor: c }); } catch (e) { console.log(e.message.replace(/.*Received/, "")); }
}
let asked = ""; try { process.stdout.write({ get constructor() { asked += "c"; return { get name() { asked += "n"; return "Once"; } }; } }); } catch (e) { console.log(asked, e.message); }
