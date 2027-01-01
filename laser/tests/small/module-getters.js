// Modules the way bundlers put them together: each export is a getter for a variable.
var __defProp = Object.defineProperty, __export = (target, all) => { for (var name in all) __defProp(target, name, { get: all[name], enumerable: true, configurable: true }) };
var a = {}, b = {}; __export(a, { one: () => one, two: () => two, late: () => late, count: () => count, text: () => text, self: () => a, calls: () => calls++, both: () => one(1) + two });
__export(b, { default: () => a, one: () => other });
function one(x) { return x + 1 } function other(x) { return x * 2 } var two = 2, count = 0, calls = 0, text = "";
const use = (m, i) => m.one(i) + (m.two ?? 0), read = (m) => m.count, words = (m) => m.text;
let s = 0; for (let i = 0; i < 300; i++) { s += use(a, i) + use(b, i) + b.default.one(i); count++; text += "x"; if (read(a) !== count || words(a).length !== count) s = NaN } console.log(s, a.count, a.text.length, a.calls, a.calls, a.both, a.self === a);
try { a.late } catch (e) { console.log(e.name) } let late = 5; console.log(a.late); late = { x: 1 }; console.log(a.late.x);
const seen = []; for (let i = 0; i < 6; i++) { if (i === 3) __defProp(a, "count", { value: "fixed", configurable: true, writable: true }); if (i === 4) __defProp(a, "count", { get() { return "own" + this.two }, configurable: true }); if (i === 5) delete a.count; seen.push(read(a)) } console.log(seen.join());
const inherits = Object.create(a); console.log(inherits.two, inherits.text.length, Object.keys(b).join(), JSON.stringify(Object.getOwnPropertyDescriptor(b, "one")), { ...b }.one === other);
one = null; try { use(a, 1) } catch (e) { console.log(e.name) } two = "changed"; console.log(a.two, a.one); __defProp(a, "two", { set(v) {}, configurable: true }); console.log(a.two);
function lazy() { let inner = 0; const m = {}; __export(m, { inner: () => inner, bump: () => bump }); function bump() { return ++inner } return m } const l1 = lazy(), l2 = lazy(); l1.bump(); l1.bump(); l2.bump(); console.log(l1.inner, l2.inner);
