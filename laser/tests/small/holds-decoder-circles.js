// show_coder in show.lsr: circles that only it has seen, of which one goes and the next one comes to the same place.
const custom = Symbol.for("nodejs.util.inspect.custom"); let junk = 0;
const work = () => { let l = []; for (let i = 0; i < 80; i++) l.push({ i, s: "x" + i, t: [i, i, i, i] }); junk += l.length; l = null; for (let i = 0; i < 80; i++) junk += ("y".repeat(100 + i)).length > 5000; };
const alone = (f) => { work(); const x = f(); work(); return x; }; // its lines have nothing else in them that stays
const ring = (n) => alone(() => { const o = { n, s: "r".repeat(9) + n }; o.o = o; return o; });
const shows = (n) => ({ [custom]() { work(); work(); return ring(n); } });
class D extends TextDecoder { get encoding() { return Array.from({ length: 12 }, (_, n) => shows(n)); } }
console.log(new D());
class E extends TextEncoder { get encoding() { return Array.from({ length: 12 }, (_, n) => shows(n)); } }
console.log(new E());
console.log(junk > 0);
