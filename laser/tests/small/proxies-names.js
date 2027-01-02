"use strict";
// What an object is called in a message: a proxy like its target, but what has a proxy among its prototypes gets nothing from there.
const t = (f) => { try { f(); console.log("fine"); } catch (e) { console.log(e.message); } };
const F = function () {}; class C {} class E2 extends Error {}
const tops = { object: () => ({}), map: () => new Map(), typed: () => new Uint8Array(2), list: () => [], error: () => new E2("m"), own: () => new C(), fn: () => F, date: () => new Date(0) };
for (const [n, top] of Object.entries(tops)) for (const how of [(x) => x, (x) => new Proxy(x, {}), (x) => Object.create(x), (x) => Object.create(new Proxy(x, {})), (x) => new Proxy(Object.create(new Proxy(x, {})), {}), (x) => { const o = { constructor: new Proxy(C, {}) }; Object.setPrototypeOf(o, x); return o; }]) {
  const o = how(top()); console.log(n); if (typeof o === "function") continue;
  t(() => { Object.defineProperty(o, "zz", { value: 1 }); o.zz = 2; }); t(() => { Object.defineProperty(o, "yy", { get() {} }); o.yy = 2; }); t(() => { new Proxy({}, { get: o }).x; }); t(() => { Reflect.ownKeys(new Proxy({}, { ownKeys: () => [o] })); }); t(() => { Object.defineProperty({}, "x", { get: o }); }); t(() => { delete Object.defineProperty(o, "ww", { value: 1 }).ww; });
}
// Where there is only a getter, the message is about the object that has it, and where a value can't be changed, about the one that is written to
class A { get x() { return 1; } } class B extends A {} Object.defineProperty(A.prototype, "v", { value: 1 });
const byHand = { __proto__: { constructor: function Named() {}, get x() { return 1; } } };
for (const o of [new A(), new B(), Object.create(new B()), new Proxy(new B(), {}), Object.create(new Proxy(new B(), {})), byHand, new Uint8Array(2), new Proxy(new Uint8Array(2), {}), Object.create(new Uint8Array(1))]) { t(() => { o.x = 1; }); t(() => { o.v = 1; }); t(() => { o.length = 1; }); t(() => { Object.assign(o, { x: 1 }); }); t(() => { Object.assign(o, { length: 1 }); }); }
t(() => { new Map().size = 1; }); t(() => { B.x = 1; B.prototype.x = 1; }); t(() => { "text".length = 1; });
