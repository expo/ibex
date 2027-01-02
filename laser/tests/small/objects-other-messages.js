"use strict";
// The messages of errors when a property can't be written, defined, deleted or found, for objects of all kinds.
// Left out, since this engine has always said it in other words: what can't be written or deleted of a function (Node shows its text), private methods given twice (Node names the class),
// `length` defined on a list with an element that has to stay, and another prototype for Object.prototype.
const t = (n, f) => { let r; try { r = String(f()); } catch (e) { r = e.name + ": " + e.message; } console.log(n + ": " + r); };
const def = (o, k, d) => () => { Object.defineProperty(o, k, d); return "fine"; };

// private names, in letters of 8 and of 16 bits
class Host { constructor(o) { return o; } }
class N8 extends Host { #name = 1; static at(o) { return o.#name; } static to(o) { o.#name = 2; } static has(o) { return #name in o; } }
class N16 extends Host { #名 = 1; static at(o) { return o.#名; } static to(o) { o.#名 = 2; } static has(o) { return #名 in o; } }
class M16 extends Host { #法() { return 1; } static call(o) { return o.#法(); } }
class G16 extends Host { get #取() { return 1; } set #置(x) {} static to(o) { o.#取 = 1; } static at(o) { return o.#置; } }
for (const [n, c] of [["8", N8], ["16", N16]]) {
  const o = {}; new c(o);
  t("twice " + n, () => new c(o)); t("not there " + n, () => c.at({})); t("not there, put " + n, () => c.to({})); t("in " + n, () => c.has(o) + " " + c.has({}));
}
t("method", () => M16.call({}));
t("no setter", () => { const o = {}; new G16(o); G16.to(o); }); t("no getter", () => { const o = {}; new G16(o); return G16.at(o); });

// typed arrays
for (const c of [Uint8Array, Float64Array, BigInt64Array]) {
  const v = c === BigInt64Array ? 1n : 1, a = () => new c(2);
  for (const k of [2, 5, -1, "1.5", "-0", 4294967295]) t(c.name + " new " + k, def(a(), k, { value: v, writable: true, enumerable: true, configurable: true }));
  t("not enumerable", def(a(), 0, { value: v, enumerable: false })); t("not configurable", def(a(), 0, { configurable: false })); t("read only", def(a(), 0, { writable: false })); t("getter", def(a(), 1, { get() {} }));
  t("delete", () => { const x = a(); return delete x[0]; }); t("delete behind", () => { const x = a(); return delete x[2]; });
  t("no more", def(Object.preventExtensions(a()), 5, { value: v })); t("no more, name", def(Object.preventExtensions(a()), "x", { value: v })); t("freeze", () => Object.freeze(a())); t("seal", () => Object.seal(a()));
}

// lists and their length
const fixed = (l, w) => { Object.defineProperty(l, "length", { writable: false }); return l; };
t("push", () => fixed([1]).push(2)); t("push 2", () => fixed([]).push(1, 2)); t("push 0", () => fixed([1]).push()); t("pop", () => fixed([1]).pop()); t("pop none", () => fixed([]).pop()); t("shift", () => fixed([1, 2]).shift());
t("unshift", () => fixed([1]).unshift(0)); t("splice", () => fixed([1, 2]).splice(0, 1).length); t("put behind", () => { fixed([1])[1] = 2; }); t("put far", () => { fixed([1])[9] = 2; }); t("put length", () => { fixed([1]).length = 0; });
t("same length", () => { const l = fixed([1]); l.length = 1; return l.length; }); t("define behind", def(fixed([1]), 1, { value: 2 })); t("define length", def(fixed([1]), "length", { value: 0 })); t("writable again", def(fixed([1]), "length", { writable: true }));
t("bad length", () => { [].length = -1; }); t("bad length, define", def([], "length", { value: 1.5 })); t("length getter", def([], "length", { get() {} })); t("length shown", def([], "length", { enumerable: true }));
t("stuck", () => { const l = [1, 2, 3]; Object.defineProperty(l, 1, { configurable: false }); l.length = 0; });
for (const [n, f] of [["frozen", Object.freeze], ["sealed", Object.seal], ["closed", Object.preventExtensions]]) {
  t(n + " push", () => f([1]).push(2)); t(n + " pop", () => f([1]).pop()); t(n + " shift", () => f([1, 2]).shift()); t(n + " unshift", () => f([1]).unshift(0)); t(n + " put", () => { f([1])[0] = 5; return "fine"; }); t(n + " put behind", () => { f([1])[1] = 5; });
  t(n + " length", () => { f([1]).length = 0; return "fine"; }); t(n + " delete", () => delete f([1])[0]); t(n + " define", def(f([1]), 0, { value: 7 })); t(n + " define behind", def(f([1]), 1, { value: 7 })); t(n + " length 2", () => { f([1]).length = 2; return "fine"; });
  const o = () => f({ a: 1, get g() { return 1; } });
  t(n + " o put", () => { o().a = 2; return "fine"; }); t(n + " o new", () => { o().b = 2; }); t(n + " o getter", () => { o().g = 2; }); t(n + " o delete", () => delete o().a); t(n + " o define", def(o(), "a", { value: 3 })); t(n + " o define new", def(o(), "b", { value: 3 }));
  t(n + " o symbol", () => { o()[Symbol("s")] = 1; }); t(n + " o proto", () => Object.setPrototypeOf(o(), {}) && "fine"); t(n + " o name 16", () => { o().名 = 2; }); t(n + " o define 16", def(o(), "名", { value: 3 })); t(n + " o i", () => { o()[7] = 1; });
}

// texts, functions, others
t("text put", () => { "abc"[0] = "x"; }); t("text length", () => { "abc".length = 1; }); t("text new", () => { "abc".x = 1; }); t("String put", () => { new String("abc")[0] = "x"; }); t("String delete", () => delete new String("abc")[0]); t("String define", def(new String("abc"), 0, { value: "x" }));
t("String length", def(new String("abc"), "length", { value: 4 })); t("number", () => { (5).x = 1; }); t("symbol", () => { Symbol("s").x = 1; }); t("null", () => { null.x = 1; }); t("undefined", () => undefined.名);
t("round", () => { const a = {}; Object.setPrototypeOf(a, Object.create(a)); });
t("above", () => { Object.create(Object.freeze({ a: 1 })).a = 2; }); t("above 16", () => { Object.create(Object.freeze({ 名: 1 })).名 = 2; }); t("above list", () => { Object.create(Object.freeze([1]))[0] = 2; }); t("both", def({}, "a", { get() {}, value: 1 })); t("bad getter", def({}, "a", { get: 1 })); t("no rules", def({}, "a", 1));
