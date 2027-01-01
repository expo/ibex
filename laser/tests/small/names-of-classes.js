// A class that gets its name from the property it is for keeps the `name` that it gives itself. Left out: a static method or getter called `name`, where
// V8 puts the other name over it, against the specification.
const d = f => { const x = Object.getOwnPropertyDescriptor(f, "name"); return x ? String(x.value) + ":" + [x.writable, x.enumerable, x.configurable].map(Number).join("") : "none"; };
function lit(k) {
  return [{ [k]: class { static name = "custom"; } }[k], { [k]: class { static name = 5; } }[k], { [k]: class {} }[k], { [k]: function () {} }[k], { [k]: () => 1 }[k],
    { [k]: function named() {} }[k], { [k]: class Named {} }[k], { [k]: class { static ["na" + "me"] = "c"; } }[k], { [k]: class { static { delete this.name; } } }[k],
    { [k]: class { static { Object.defineProperty(this, "name", { value: "z", enumerable: true, configurable: true }); } } }[k]].map(d).join(" ");
}
for (const k of ["custom", "other", "name", "", "7", Symbol("sy"), Symbol()]) console.log(String(k), "|", lit(k));
// With `__proto__` and accessors beside it, a literal is made in another way.
function mixed(k) { const o = { __proto__: null, get a() { return 1; }, [k]: class { static name = "own"; }, [k + "2"]: class {}, [k + "3"]: () => 2 }; return [o[k], o[k + "2"], o[k + "3"]].map(d).join(" "); }
console.log(mixed("own"), mixed("p"));
// The same place again and again, each time with another name.
const all = []; for (let i = 0; i < 300; i++) { const k = "k" + i % 7; all.push({ [k]: () => i }[k], { [k]: class { static name = "k" + i % 3; } }[k], { [k]: class { at() { return i; } } }[k]); }
console.log(all.length, all.slice(0, 24).map(d).join(" ")); let sum = 0; for (const f of all) sum = (sum * 31 + d(f).length * 7 + d(f).charCodeAt(1)) % 1000003; console.log(sum);
const m = {}; m.x = class {}; console.log(d(m.x)); let y; ({ y = class { static name = "in"; } } = {}); console.log(d(y));
const { [("z")]: z = class { static name = 3; } } = {}; console.log(d(z));
