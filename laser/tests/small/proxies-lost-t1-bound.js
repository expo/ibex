// call() in run.c calls BND(r)->f with BND(r)->self, and nobody holds the bound function: a getter that takes itself away while the trap is looked for.
const litter = () => { const l = []; for (let i = 0; i < 40; i++) l.push({ i, s: "litter " + i }, ["junk" + i, i]); return l.length; };
const alone = (f) => { litter(); const x = f(); litter(); return x; };
const seen = [], o = {};
const fn = new Proxy(function () {}, { get apply() { delete o.x; litter(); litter(); return (t, self) => { seen.push(JSON.stringify(self)); return 1; }; } });
for (let n = 0; n < 3; n++) {
  Object.defineProperty(o, "x", { configurable: true, get: alone(() => Function.prototype.bind.call(fn, alone(() => ({ me: "x".repeat(40) + n, more: [n] })))) });
  try { console.log(Reflect.get(o, "x")); } catch (e) { console.log(e.name, e.message); }
}
console.log(seen.join());
