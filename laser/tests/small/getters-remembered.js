// Places in compiled code that find a getter above objects of several kinds, over and over: they give what it gives.
const len = x => x.byteLength, size = x => x.size, at = (o, k) => o[k], tag = x => x[Symbol.toStringTag], area = x => x.area, str = l => l.map(String).join(" ");
class Shape { constructor(w) { this.w = w } get area() { return this.w * 2 } } class Deep extends Shape { constructor(w) { super(w); this.d = 1 } } class Own { constructor() { this.area = "own" } }
const u = new Uint8Array(48), v = new DataView(u.buffer, 8), m = new Map([[1, 2]]), s = new Set([1, 2, 3]), f = new Float64Array(3);
const l = [new Shape(1), new Deep(2), new Own, { area: 3 }, { w: 5, get area() { return "got " + this.w } }, Object.create(new Shape(7))];
const all = () => str([len(u), len(v), len(u.buffer), len(f), len("text"), size(m), size(s), size(u), tag(u), tag(m), at({}, "__proto__") === Object.prototype, at(l[0], "area"), at(u, "byteLength"), at(f, "byteOffset"), at(/x/g, "flags"), ...l.map(area), ...l.map(x => at(x, "area"))]);
const one = all(); console.log(one); for (let i = 0; i < 20; i++) if (all() !== one) { console.log("differs in round", i, all()); break }
Object.defineProperty(Shape.prototype, "area", { get() { return "new" }, configurable: true }); console.log(all()); delete Shape.prototype.area; console.log(all()); console.log(all());
// The same for objects that get a property of their own, which hides the getter.
const kinds = [() => new Uint8Array(4), () => new Float64Array(2), () => new DataView(new ArrayBuffer(9)), () => new ArrayBuffer(7), () => new Map([[1, 1]]), () => new Set, () => [1, 2], () => () => 1], both = x => str([x.byteLength, x.size, x.more, at(x, "byteLength"), at(x, "size")]);
for (const k of kinds) { const a = k(), b = k(); const p = [both(a), both(a), both(b)]; for (const n of ["byteLength", "size", "more"]) Object.defineProperty(a, n, { value: "mine", configurable: true }); p.push(both(a), both(a), both(b)); delete a.byteLength; delete a.size; p.push(both(a), both(b)); console.log(p.join(" | ")) }
