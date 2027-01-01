// What the C did wrong.
"use strict";
const say = (...a) => console.log(a.join(" "));
function keys_of(l) { const k = Reflect.ownKeys(l); return k.length + ": " + k.slice(0, 8).map(String).join(","); }
{ const a = [1]; a[5000000] = 2; say("far", keys_of(a), a.length, a[4999999], a[5000000], 3 in a); }
{ const a = [1]; a.length = 5000001; say("long", keys_of(a), a.length, a[7], 7 in a); a[3] = 5; say(keys_of(a), a.indexOf(5)); }
{ const a = [1.5, 2.5]; a[3000000] = 7.5; say("numbers", keys_of(a), a.length); a.length = 1; say(keys_of(a)); a.push(3); say(keys_of(a)); }
{ const a = ["x", "y"]; a.length = 2000000; say("texts", keys_of(a), a.length); a.length = 2; a.push("z"); say(keys_of(a), a.join()); }
{ const a = [true]; for (let i = 0; i < 40; i++) a.push(false); a.length = 3; a.length = 1500000; say("truths", keys_of(a), a.length); }
{
	const l = [1, 2, 3, 4]; Object.defineProperty(l, 1, { value: 7, configurable: false });
	let e = ""; try { l.length = 0; } catch (x) { e = x.constructor.name; } say("stays", keys_of(l), l.length, e);
	say(Reflect.set(l, "length", 1), l.length, Reflect.defineProperty(l, "length", { value: 0 }), l.length, Reflect.set(l, "length", 2), l.length);
	const s = Object.seal([1, 2, 3]); say(Reflect.set(s, "length", 1), s.length, Reflect.set(s, "length", 3), Reflect.set(s, "length", 5), s.length);
	const f = Object.freeze([1, 2, 3]); say(Reflect.set(f, "length", 3), Reflect.set(f, "length", 1), f.length);
}
{
	class A { #жук = 1; #é = 2; #a = 3; get #ё() { return 4; } static #щ = 5; sum() { return this.#жук + this.#é + this.#a + this.#ё + A.#щ; } inc() { this.#жук++; return this; } }
	const o = new A().inc(); o.ж = 1; say("private", o.sum(), keys_of(o), keys_of(A), JSON.stringify(o), Object.keys(o).length);
	Object.freeze(o); o.inc(); say(o.sum(), Object.isFrozen(o), JSON.stringify(Object.getOwnPropertyDescriptors(o)));
	const p = {}; p.Ё = 1; p["ā"] = 2; p.Ȃ = 3; say(p.Ё, p.ā, p["Ȃ"], keys_of(p), "Ё" in p, delete p.Ё, keys_of(p));
}
