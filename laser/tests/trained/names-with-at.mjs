// A name that begins with `@` is no symbol, also if something that a symbol names comes onto the same prototype later. It may give up.
const late = true;
function P(v) { this.v = v; }
P.prototype["@foo"] = 5; P.prototype["@@"] = 6; P.prototype.sum = function () { return this["@foo"] + this["@@"] + this.v; };
const sym = Symbol("own");
const ask = (p) => p[Symbol.iterator] === undefined ? 0 : p[Symbol.iterator]()[0], ask2 = (p) => p[sym] ?? "none";
let out = [];
for (let i = 0; i < 40; i++) { const p = new P(i); out.push(p.sum(), ask(p), ask2(p)); if (late && i === 20) { P.prototype[Symbol.iterator] = function () { return [this.v, 1]; }; P.prototype[sym] = "sym"; } }
console.log(out.join(" "));
class K { ["@@iterator"]() { return "text"; } *[Symbol.iterator]() { yield 1; yield 2; } ["@@toStringTag"] = 3; }
const go = (k) => { let s = 0; for (const x of k) s += x; return s + k["@@iterator"]() + k["@@toStringTag"] + String(k); };
class T { ["@@iterator"]() { return [9][Symbol.iterator](); } } const bad = (t) => { try { for (const x of t) return x; } catch (e) { return e.name; } };
out = []; for (let i = 0; i < 30; i++) out.push(go(new K()), bad(new T())); console.log(out.join(" "));
