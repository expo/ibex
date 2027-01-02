// show_coder in show.lsr: the constructor that a proxy far up gives has to outlive the question what is further up.
const custom = Symbol.for("nodejs.util.inspect.custom"); let junk = 0;
const work = () => { let l = []; for (let i = 0; i < 80; i++) l.push({ i, s: "x" + i, t: [i, i, i, i] }); junk += l.length; l = null; for (let i = 0; i < 80; i++) junk += ("y".repeat(100 + i)).length > 5000; };
const alone = (f) => { work(); const x = f(); work(); return x; }; // its lines have nothing else in them that stays
const d = new TextDecoder(), P = TextDecoder.prototype, C = Object.getOwnPropertyDescriptor(P, "constructor");
delete P.constructor;
Object.setPrototypeOf(P, new Proxy({}, {
  getOwnPropertyDescriptor(x, k) { return k === "constructor" ? { value: alone(() => { const F = function () {}; Object.defineProperty(F, "name", { value: "Made" + "-made".repeat(40) }); return F; }), configurable: true, enumerable: false, writable: true } : undefined; },
  getPrototypeOf() { work(); work(); return Object.prototype; },
}));
console.log(d);
Object.setPrototypeOf(P, Object.prototype); Object.defineProperty(P, "constructor", C);
console.log(junk > 0);
