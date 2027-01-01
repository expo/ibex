// structuredClone when getters, names and iterators of the program change something meanwhile
{ // An error's message and cause are read before its name
	const e = new [Error][0]("orig");
	e.cause = 1;
	Object.defineProperty(e, "name", {
		get() { e.message = "changed"; e.cause = 2; return "RangeError"; },
		configurable: true
	});
	const c = structuredClone(e);
	console.log(c.constructor.name, c.message, c.cause);
}
{ // An error's stack can come from a getter
	const e = new [Error][0]("m");
	Object.defineProperty(e, "stack", { get() { return "OWN_STACK"; }, configurable: true });
	console.log(structuredClone(e).stack);
}
{ // A getter removes a property that comes later
	const o = { a: 1 };
	Object.defineProperty(o, 0, {
		enumerable: true,
		get() { delete o.a; return 2; }
	});
	console.log(structuredClone(o));
}
{ // An element that isn't enumerable becomes a gap
	const a = [1, 2, 3];
	Object.defineProperty(a, 1, { value: 20, enumerable: false });
	const c = structuredClone(a);
	console.log(c, 1 in c, c.length);
}
{ // Two views of the same memory, also if nobody has asked for the buffer yet
	const u1 = new Uint8Array([1, 2, 3]);
	const c1 = structuredClone({ u: u1, get b() { return u1.buffer; } });
	console.log("lazy buf:", c1.u.buffer === c1.b);

	const u2 = new Uint8Array([1, 2, 3]);
	const v2 = u2.subarray(1);
	const c2 = structuredClone([u2, v2]);
	console.log("subarray:", c2[0].buffer === c2[1].buffer);
}
{ // A TextEncoder is a plain object for it
	console.log(structuredClone(new TextEncoder()));
	console.log(structuredClone(new TextDecoder()));
}
{ // What a getter writes into a buffer that is handed over
	const b = new ArrayBuffer(4);
	const u = new Uint8Array(b);
	u[0] = 1;
	const c = structuredClone({ get a() { u[0] = 99; return 1; }, b }, { transfer: [b] });
	console.log(new Uint8Array(c.b)[0]);
}
{ // An object that changes its form on the way stays the same one
	function make(v) { return { a: v, b: 1 }; }
	const o = make(null);
	o.a = { get x() { o.extra = 99; return o; } };
	const c = structuredClone(o);
	console.log(c.a.x === c, c.extra);

	const u = new Uint8Array(4);
	const o2 = { u, get g() { u.extra = 1; return u; } };
	const c2 = structuredClone(o2);
	console.log(c2.u === c2.g);
}
{ // So does a short list
	function makeTuple(x) { return [x, 1]; }
	const a = makeTuple(null);
	a[0] = { get g() { a.push(2); return a; } };
	const ca = structuredClone(a);
	console.log("tuple:", ca[0].g === ca, ca.length);
}
{ // What a getter of an element adds, the copy of a dense list has too
	const a = [1, 2];
	Object.defineProperty(a, 0, {
		enumerable: true,
		get() { a.added = 99; return 10; }
	});
	console.log(structuredClone(a));
}
{ // `transfer` is no list
	try { structuredClone(1, { transfer: {} }); } catch (e) { console.log(e.name, e.message); }
}
{ // What an error is asked for, and in which order
	const show = (n, e) => { try { const c = structuredClone(e); console.log(n, c.constructor.name, c.message, c.cause, String(c.stack).split("\n")[0], Object.getOwnPropertyNames(c).join()); } catch (x) { console.log(n, "threw", x.name, x.message); } };
	const make = (setup) => { const e = new Error("m"); e.stack = "S"; const log = []; setup(e, log); show(log.join() || "-", e); console.log(log.join()); };
	const get = (o, k, f) => Object.defineProperty(o, k, { get: f, configurable: true });
	make((e, l) => { get(e, "name", () => { l.push("name"); return "TypeError"; }); get(e, "message", () => { l.push("message"); return "x"; }); get(e, "cause", () => { l.push("cause"); return "x"; }); get(e, "stack", () => { l.push("stack"); return "x"; }); });
	make((e, l) => { e.message = { toString() { l.push("text"); return "own"; } }; e.cause = { get a() { l.push("a"); return 1; } }; e.name = { toString() { l.push("name"); return "RangeError"; } }; });
	make((e) => { e.name = Symbol("n"); }); make((e) => { e.message = Symbol("m"); }); make((e) => { e.stack = 5; }); make((e) => { delete e.stack; Object.setPrototypeOf(e, { stack: "far", name: "URIError" }); });
	make((e) => get(e, "name", () => { throw new RangeError("name"); })); make((e) => get(e, "stack", () => { throw new RangeError("stack"); })); make((e) => { e.cause = e; }); make((e) => { e.cause = undefined; }); make((e) => Object.setPrototypeOf(e, null));
}
{ // Objects whose names are made at run time: the copy has to find them, too
	const big = (n) => { const o = {}; for (let i = 0; i < n; i++) o["k" + i] = "v" + i; return o; };
	const r = []; for (let n = 1; n < 40; n++) { const c = structuredClone(big(n)); let miss = 0; for (let i = 0; i < n; i++) if (c["k" + i] !== "v" + i) miss++; if (miss) r.push(n + ":" + miss); } console.log(r.join(" "));
	const lit = { a0: 1, a1: 1, a2: 1, a3: 1, a4: 1, a5: 1, a6: 1, a7: 1, a8: 1, a9: 1, b0: 1, b1: 1, b2: 1, b3: 1, b4: 1, b5: 1, b6: 1, b7: 1, b8: 1, b9: 1 }; const c = structuredClone(lit); console.log(c.a0, c.a9, c.b9, c.b0);
	const j = JSON.parse(JSON.stringify(big(30))); console.log(j.k7, structuredClone(j).k7, structuredClone(j).k29);
}
{ // Lists with gaps, and with elements that are far away
	const show = (a) => { try { const b = structuredClone(a); console.log(Object.keys(b).join(), b.length); } catch (e) { console.log(e.name, e.message); } };
	{ const a = [1, , 3]; a.x = 1; show(a); } { const a = [, { a: 1 }, , 4]; a.length = 9; a.y = 2; show(a); }
	{ const a = [1, 2, 3, 4]; a[5000000] = { a: 1 }; a.x = 1; show(a); } { const a = [{}]; a.length = 100000; show(a); } { const a = [,]; a.length = 3000000; show(a); }
	{ const a = [{ get g() { a.push(5); a.late = 1; delete a[1]; return 1; } }, 2, 3]; show(a); } { const a = [{ get g() { a.push(5); a.late = 1; delete a[2]; return 1; } }, , 2, 3]; show(a); }
	{ const a = [{ get g() { a.length = 1; return 1; } }, 2, 3]; show(a); } { const a = [1, 2]; Object.defineProperty(a, "1", { get() { a[0] = 7; return 8; }, enumerable: true }); console.log(structuredClone(a)); }
}
{ // What `transfer` can be
	const t = (n, f) => { try { console.log(n, structuredClone(1, { transfer: f() })); } catch (e) { console.log(n, "threw", e.name, e.message); } };
	const step = (...a) => ({ [Symbol.iterator]: () => ({ next: () => a.shift() }) });
	t("nothing", () => undefined); t("null", () => null); t("text", () => "ab"); t("number", () => 5); t("set", () => new Set()); t("list", () => []); t("one", () => [1]); t("object", () => [{}]); t("second", () => [new ArrayBuffer(1), "x"]);
	t("no iterator", () => ({ [Symbol.iterator]: 5 })); t("iterator 5", () => ({ [Symbol.iterator]: () => 5 })); t("no next", () => ({ [Symbol.iterator]: () => ({}) })); t("step 5", () => step(5)); t("done", () => step({ done: true })); t("throws", () => ({ get [Symbol.iterator]() { throw new RangeError("mine"); } }));
	{ const b = new ArrayBuffer(4); t("twice", () => [b, b]); console.log(b.byteLength); t("generator", () => (function* () { yield b; })()); console.log(b.byteLength); t("gone", () => [b]); }
	{ const b = new ArrayBuffer(4), u = new Uint8Array(b); const c = structuredClone({ get g() { b.transfer(); return 1; }, b }, { transfer: [b] }); console.log(c.b.byteLength, b.byteLength, u.length); }
}
