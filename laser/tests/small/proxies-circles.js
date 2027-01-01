"use strict";
// An object below its own proxy has prototypes without end. Node goes past 102400 proxies and gives up, and so do we: wherever something looks for one, or for a name.
const tell = (what, f) => { let r; try { r = String(f()); } catch (e) { r = e.name + ": " + e.message; } console.log(what + " -> " + r); };
const round = (h = {}) => { const t = { a: 1 }, p = new Proxy(t, h); Object.setPrototypeOf(t, p); return p; };
class C {}
const walks = { isPrototypeOf: (p) => C.prototype.isPrototypeOf(p), instanceof: (p) => p instanceof C, hasInstance: (p) => Function.prototype[Symbol.hasInstance].call(C, p), bound: (p) => p instanceof C.bind(), __lookupGetter__: (p) => Object.prototype.__lookupGetter__.call(p, "x"), __lookupSetter__: (p) => Object.prototype.__lookupSetter__.call(p, "x"),
  forin: (p) => { const l = []; for (const k in p) l.push(k); return l; }, gone: (p) => { const l = []; for (const k in new Proxy({ b: 1, c: 2 }, { getPrototypeOf: () => l.length ? p : null })) l.push(k); return l; } };
for (const [name, f] of Object.entries(walks)) {
  tell(name, () => f(round()));
  if (name === "bound" || name === "hasInstance") continue;
  let n = 0; tell(name + " with a trap", () => f(round({ getPrototypeOf(t) { n++; return Reflect.getPrototypeOf(t); } }))); if (name[0] !== "_") console.log(n);
}
