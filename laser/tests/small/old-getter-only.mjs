// The prototype of a function that is used as a class has a getter and no setter: what is set there is refused, also in an object that has a place for the name.
function P(v) { this.v = v; }
Object.defineProperty(P.prototype, "only", { get() { return "only" + this.v; }, configurable: true });
function put(p) { p.only = 3; return p.only; }
let r = ""; for (let i = 0; i < 3; i++) { try { r += put(new P(i)); } catch (e) { r += e.name; } }
console.log(r);
