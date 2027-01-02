// The name of a class that a getter makes anew has to outlive the question whether the object belongs to it.
let junk = 0;
const work = () => { let l = []; for (let i = 0; i < 80; i++) l.push({ i, s: "x" + i, t: [i, i, i, i] }); junk += l.length; l = null; for (let i = 0; i < 80; i++) junk += ("y".repeat(100 + i)).length > 5000; };
const alone = (f) => { work(); const x = f(); work(); return x; };
const F = function () {};
Object.defineProperty(F, "name", {
  get() { return alone(() => "MyClass-" + "x".repeat(200)); }
});
Object.defineProperty(F, Symbol.hasInstance, {
  value() { work(); work(); return true; }
});
const o = Object.create({ constructor: F });
console.log(o);
console.log(junk > 0);
