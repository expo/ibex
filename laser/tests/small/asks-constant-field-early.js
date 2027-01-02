// A field that always holds the same is read by unknown code before the constructor has come to it.
"use strict";
const out = []; const get = (o) => o.other, geti = (o, k) => o[k], has = (o, k) => k in o, own = (o, k) => Object.hasOwn(o, k);
const look = (o) => { out.push([get(o), geti(o, "other"), has(o, "other"), own(o, "other"), Object.keys(o).join("+"), get(o) === undefined].join()); };
class Base { constructor(f) { if (f) f(this); this.first = 1; if (f) f(this); } }
class Sub extends Base { opt = 10; other = 2; last = "x"; constructor(f) { super(f); if (f) f(this); this.z = 3; } }
class Two extends Base { other = "two"; opt = 1; }
for (let i = 0; i < 4; i++) { get({ other: i }); geti({ other: "s", a: 1 }, "other"); get(new Sub()); get(new Two()); get(new Sub(look)); get(new Two(look)); }
const s = new Sub(); console.log(get(s)); delete s.other; console.log(get(s), geti(s, "other"), Object.keys(s).join()); s.other = 2; console.log(get(s), Object.keys(s).join());
function Old(f) { if (f) f(this); this.a = 1; this.other = 5; if (f) f(this); } for (let i = 0; i < 4; i++) { get(new Old()); get(new Old(look)); }
console.log(out.join("\n"));
