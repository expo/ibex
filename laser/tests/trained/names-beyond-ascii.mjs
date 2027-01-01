// Names that are no ASCII in the notes of a training run: getters of instances, globals, methods added to built-in objects.
class P { constructor(n) { this.n = n; } m() { return this.n + 1; } }
const ps = []; for (let i = 0; i < 5; i++) { const p = new P(i); Object.defineProperty(p, "\u00e9", { get() { return this.n * 2; }, configurable: true, enumerable: true }); ps.push(p); }
globalThis["gl\u00fcck"] = 5; Array.prototype["l\u00e4nge"] = function () { return this.length; };
let s = 0; for (let k = 0; k < 2000; k++) for (const p of ps) s += p.m() + p["\u00e9"]; console.log(s, globalThis["gl\u00fcck"], [1, 2]["l\u00e4nge"](), Object.keys(ps[0]).join());
