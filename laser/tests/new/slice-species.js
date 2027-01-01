// How long a copy is was settled before the arguments shrink the array, and Array[Symbol.species] is asked each time.
const show = (what, a) => console.log(what, a.length, a.map((x, i) => i + "=" + (typeof x === "object" ? "o" : x)).join(), Object.keys(a).join(), Array.isArray(a), a.constructor.name);
const at = (a, n, v) => ({ valueOf() { a.length = n; return v; } });
{ const a = [11, 22, 33, 44]; show("start", a.slice(at(a, 1, 0))); }
{ const a = [1, 2, 3, 4]; show("end", a.slice(1, at(a, 0, 4))); }
{ const a = [1, 2, 3, 4]; show("both", a.slice(at(a, 3, 1), at(a, 2, -1))); }
{ const a = [1, 2, 3, 4]; show("grown", a.slice(1, { valueOf() { a.push(5, 6); return 9; } })); }
{ const a = ["a", "b", "c", "d"]; show("splice", a.splice(1, at(a, 2, 3), "x")); show("left", a); }
{ const a = [1, 2, 3, 4]; show("splice start", a.splice(at(a, 1, 0), 2)); show("left", a); }
{ const a = new Array(200000).fill(7); const b = a.slice(at(a, 2, 0)); console.log("long", b.length, Object.keys(b).join(), 199999 in b); b.push(1); console.log(b.length, b[200000]); }
{ const a = [1, , 3]; const b = a.slice(); console.log("gap", b.length, 1 in b, 2 in b); }
const all = {
  slice: a => a.slice(1), splice: a => a.splice(0, 1), map: a => a.map(x => x * 2), filter: a => a.filter(x => x > 4),
  concat: a => a.concat([9], 8), flat: a => a.flat(), flatMap: a => a.flatMap(x => [x, x]), toSpliced: a => a.toSpliced(0, 1), with: a => a.with(0, 1),
};
const usual = Object.getOwnPropertyDescriptor(Array, Symbol.species);
const each = (what, get, make = () => [4, 5, 6]) => {
  for (const k of Object.keys(all)) {
    let calls = 0, r; const a = make();
    Object.defineProperty(Array, Symbol.species, { configurable: true, get() { calls++; return get(a, this); } });
    try { r = all[k](a); } catch (e) { r = e.name + ": " + e.message; }
    Object.defineProperty(Array, Symbol.species, usual);
    if (typeof r === "string") console.log(what, k, calls, r); else show(what + " " + k + " " + calls, r);
    show("  from", a);
  }
};
each("same", () => Array);
each("this", (a, self) => self);
each("none", () => undefined);
each("null", () => null);
class Mine extends Array { get mine() { return true; } }
each("mine", () => Mine);
each("bad", () => 5);
each("arrow", () => () => 1);
each("throws", () => { throw new RangeError("no"); });
each("shrinks", a => { a.length = 1; return Array; });
each("grows", a => { a.push(7, 8); return undefined; });
each("names", a => { a.extra = 1; return Array; }, () => ["p", "q", "r"]);
class Sub extends Array {}
each("subclass", (a, self) => (console.log(self.name), Array), () => Sub.from([4, 5, 6]));
// A property in place of the getter.
Object.defineProperty(Array, Symbol.species, { configurable: true, value: Mine, writable: true });
console.log([1, 2].map(x => x).mine, [1, 2].slice().mine); Array[Symbol.species] = undefined; console.log([1, 2].slice().mine, [3].concat(4).length);
Object.defineProperty(Array, Symbol.species, usual);
console.log([1, 2].map(x => x).mine, [1, 2].slice(1)[0]);
delete Array[Symbol.species]; console.log([1, 2].slice(1)[0], [1, 2].filter(x => x > 1)[0]); Object.defineProperty(Array, Symbol.species, usual);
// A constructor of its own, or none.
{ const a = [1, 2, 3]; a.constructor = { [Symbol.species]: Mine }; console.log(a.slice(1).mine, a.map(x => x).mine); a.constructor = undefined; console.log(a.slice(1).mine, a.slice(1).length); a.constructor = 3; try { a.slice(); } catch (e) { console.log(e.name); } }
let sum = 0; for (let i = 0; i < 2000; i++) { const a = [i, i + 1, i + 2]; sum += a.slice(1).length + a.map(x => x + 1)[2] + a.filter(x => x & 1).length; } console.log(sum);
