"use strict";
// SUPERSET in run.c: `p` is what stands above the object of the method. A `set` trap takes it away from there and says no; refused_above(p, …) looks at p then.
const litter = () => { const l = []; for (let i = 0; i < 40; i++) l.push({ i, s: "litter " + i }, ["junk" + i, i]); return l.length; };
const alone = (f) => { litter(); const x = f(); litter(); return x; };
const target = {}, handler = { set() { Object.setPrototypeOf(home, null); litter(); litter(); return false; } };
const home = { put(x) { super.x = x; } }, put = home.put;
for (let n = 0; n < 3; n++) {
  Object.setPrototypeOf(home, alone(() => new Proxy(target, handler)));
  try { put.call(home, 1); console.log("fine"); } catch (e) { console.log(e.name, e.message); }
}
