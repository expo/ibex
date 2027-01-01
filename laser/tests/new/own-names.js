// Properties of an object's own that something above it has too, by symbols and names in variables; private `in`
"use strict";
const S = Symbol("s"), T = Symbol("t"), A = Symbol("accessor"), R = Symbol("fixed"); const proto = { [S]: "above", named: "above", get [A]() { return "getter"; }, set [A](v) { this.seen = v; } }; Object.defineProperty(proto, R, { value: "fixed" }); Object.defineProperty(proto, "fixedname", { value: 1 });
class K { constructor(k, n, v) { this.first = 1; this[k] = v; this[n] = v; } method() { return "class"; } } K.prototype[S] = "class"; K.prototype.named = "class";
const put = (o, k, v) => { try { o[k] = v; return "ok"; } catch (e) { return e.constructor.name; } };
for (let i = 0; i < 300; i++) {
  const o = Object.create(proto), r = [put(o, S, i), put(o, "named", i), put(o, A, i), put(o, R, i), put(o, "fixedname", i), put(o, T, i), put(o, "toString", i), put(o, "__proto__", null)], k = new K(i % 2 ? S : T, i % 2 ? "named" : "other", i), d = {};
  put(d, "constructor", i); put(d, "toString", i); put(d, "key" + i % 7, i);
  if (i % 60 === 0) console.log(r.join(), String(o[S]), o.named, o.seen, String(o[R]), Reflect.ownKeys(o).length, k[S], k.named, k.other, k.first, k.method(), Reflect.ownKeys(k).map(String).join(), Object.keys(d).join(), d.constructor, proto[S], proto.named);
  delete o[S]; k.method = i; if (i % 60 === 0) console.log(o[S], k.method, Object.keys(k).join());
}
class P { #s; #m() {} static has(v) { return #s in v; } static hasM(v) { return #m in v; } static get(v) { return v !== null && typeof v === "object" && #s in v ? v.#s : null; } constructor(s) { this.#s = s; } } class Q extends P { #s = "q"; static hasQ(v) { return #s in v; } } class Other { #s = 1; }
const l = [new P(1), new Q(2), new Other(), {}, [], new Map(), Object.create(new P(3)), new Proxy(new P(4), {}), () => 1, P]; let n = 0;
for (let i = 0; i < 200; i++) for (const v of l) { n += P.has(v) + 2 * P.hasM(v) + 4 * Q.hasQ(v) + (P.get(v) ?? 0); }
console.log(n, l.map((v) => [P.has(v), P.hasM(v), Q.hasQ(v), P.get(v)].join("/")).join(" "), P.get(null), P.get(5)); for (const v of [1, null, "x"]) try { P.has(v); } catch (e) { console.log(e.constructor.name); }
