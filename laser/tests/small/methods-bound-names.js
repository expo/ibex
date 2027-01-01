"use strict";
// The name of a bound function is put together when somebody asks for it. All ways to ask, each on a function that nobody has asked before.
function f(a, b, c) { return [this, a, b, c]; }
const ways = {
  name: (g) => g.name, own: (g) => JSON.stringify(Object.getOwnPropertyDescriptor(g, "name")), keys: (g) => Object.getOwnPropertyNames(g).join(), all: (g) => JSON.stringify(Object.getOwnPropertyDescriptors(g)),
  length: (g) => g.length + g.name, has: (g) => g.hasOwnProperty("name") + " " + ("name" in g) + g.name, del: (g) => delete g.name && g.name, again: (g) => { delete g.name; return g.bind().name + "|"; },
  define: (g) => { Object.defineProperty(g, "name", { enumerable: true }); return JSON.stringify(Object.getOwnPropertyDescriptor(g, "name")) + JSON.stringify(Object.entries(g)); },
  value: (g) => { Object.defineProperty(g, "name", { value: "z" }); return g.bind().name; }, number: (g) => { Object.defineProperty(g, "name", { value: 7 }); return g.bind().name + "|"; },
  add: (g) => { g.extra = 1; return g.name + g.bind().name + Object.keys(g); }, freeze: (g) => { Object.freeze(g); return Object.isFrozen(g) + g.name + g.bind().name + Object.isFrozen(g.bind()); },
  proto: (g) => { Object.setPrototypeOf(g, null); return Object.getPrototypeOf(g.bind) === undefined; }, proto2: (g) => { const p = { __proto__: Function.prototype, own: 5 }; Object.setPrototypeOf(g, p); const h = g.bind(); return h.own + h.name + (Object.getPrototypeOf(h) === p); },
  proto3: (g) => { Object.setPrototypeOf(g, null); const h = Function.prototype.bind.call(g); return Object.getPrototypeOf(h) + Object.getOwnPropertyDescriptor(h, "name").value; },
  bind: (g) => g.bind().name + g.name, twice: (g) => g.bind(1).bind(2).length + g.bind().bind().name, call: (g) => g.bind(1, 2).bind(3)().join(), text: (g) => String(g), log: (g) => { console.log(g); return ""; },
  made: (g) => Object.getOwnPropertyNames(new (g.bind())()).length + g.name, len: (g) => { Object.defineProperty(g, "length", { value: 9.7 }); return g.bind(0).length + g.bind(0).name; }, inf: (g) => { Object.defineProperty(g, "length", { value: Infinity }); return g.bind(0).length; },
  seal: (g) => { Object.preventExtensions(g); return Object.isExtensible(g) + " " + Object.isExtensible(g.bind()) + g.name; }, assign: (g) => { const o = Object.assign({}, g); return Object.keys(o).length + g.name; }, set: (g) => { try { g.name = "q"; } catch (e) { return e.name; } return g.name; },
};
for (const k in ways) { for (const make of [() => f.bind(0), () => f.bind(0).bind(1), () => f.bind().bind().bind(), () => Math.max.bind(0).bind(1), () => class A { static x = 1; }.bind(), () => (() => 1).bind(), () => ({ m() {} }).m.bind().bind()]) { let r; try { r = ways[k](make()); } catch (e) { r = e.name; } console.log(k, r); } }
let g = f; for (let i = 0; i < 3000; i++) g = g.bind(); console.log(g.name.length, g.length, g(1, 2)[1], g(1, 2).length);
