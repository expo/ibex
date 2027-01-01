// Names of their own that functions, lists and Maps have: written again and again, with changes in between
"use strict";
const hat = { v: 0 }; function any(x) { hat.v = x; return hat.v; }
function say(x) { return x === null ? "null" : Array.isArray(x) ? "[" + x.length + "]" : typeof x === "object" ? "ob" : typeof x === "function" ? "fn" : typeof x === "symbol" ? "sym" : Object.is(x, -0) ? "-0" : String(x); }
function line(...a) { console.log(a.map(say).join(" ")); }
function tried(f) { try { return say(f()); } catch (e) { return e instanceof Error ? e.name : "thrown"; } }
function pick(i) { return any([1, 2.5, "text" + i, null, undefined, { i }, [i], -0][i & 7]); }
function count(f, n) { for (let i = 0; i < n; i++) { f.calls = f.calls + 1; f.last = pick(i); } return f; }
const makers = [() => function () { }, () => (() => 1), () => class { }, () => [1, 2, 3], () => [], () => new Map([[1, 2]]), () => new Set([1]), () => /x/g,
	() => new Date(0), () => ({}), () => new Uint8Array(4), () => async function () { }, () => function* () { }, () => Object.assign([1], { x: 1 }), () => (function () { }).bind(null)];
let at = 0;
for (const make of makers) {
	const o = any(make()); o.calls = 0; o.last = 0;
	line("count", at, count(o, 40).calls, o.last);
	// read-only, then again not
	Object.defineProperty(o, "calls", { writable: false });
	line("read-only", at, tried(() => count(o, 1)), o.calls);
	Object.defineProperty(o, "calls", { writable: true });
	line("again", at, tried(() => count(o, 3).calls));
	// a setter of its own
	let heard = 0, kept = 5;
	Object.defineProperty(o, "calls", { get() { return kept; }, set(x) { heard++; kept = x; }, configurable: true });
	line("setter", at, tried(() => count(o, 3).calls), heard, kept);
	Object.defineProperty(o, "calls", { value: 7, writable: true, configurable: true });
	line("value", at, tried(() => count(o, 3).calls), heard);
	// taken away, and there again in another place
	delete o.calls; o.other = 1; o.calls = 100;
	line("moved", at, count(o, 3).calls, o.other);
	// something inherits from it
	const heir = Object.create(o);
	line("heir", at, heir.calls, count(o, 2).calls, heir.calls);
	heir.calls = 1; line("heir's own", at, heir.calls, o.calls, count(heir, 2).calls, o.calls);
	// frozen, sealed, closed
	Object.preventExtensions(o); line("closed", at, tried(() => count(o, 1).calls), tried(() => { o.brand_new = 1; }));
	line("sealed", at, tried(() => Object.seal(o)) !== "", tried(() => count(o, 1).calls));
	if (!ArrayBuffer.isView(o)) line("frozen", at, tried(() => Object.freeze(o)) !== "", tried(() => count(o, 1).calls), o.calls);
	at++;
}
// Names that say something: length, name, prototype
function named(f, x) { f.name = x; } function long(f, x) { f.length = x; } function proto(f, x) { f.prototype = x; }
for (let i = 0; i < 20; i++) {
	const f = any(function a(b, c) { }), l = any([1, 2, 3, 4]); f.more = l.more = i;
	line("name", tried(() => named(f, "z")), f.name, tried(() => long(f, 9)), f.length);
	Object.defineProperty(f, "name", { writable: true }); line("name 2", tried(() => named(f, "z" + i)), f.name);
	proto(f, { hello: i }); line("prototype", new f().hello, l.more, f.more);
	line("length", tried(() => long(l, i % 4)), l.length, l.join(), tried(() => long(l, -1)), tried(() => long(l, 1.5)));
}
// Symbols, and what is written has to live on
const mark = Symbol("s");
function sym(o, x) { o[mark] = x; return o[mark]; }
for (let i = 0; i < 200; i++) { const o = any(i & 1 ? [i] : () => i); o[mark] = 0; sym(o, { deep: { i } }); const junk = []; for (let j = 0; j < 20; j++) junk.push({ j }); if (i % 20 == 0) line("symbol", o[mark].deep.i, junk.length); }
