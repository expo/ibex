// Maps and sets from what is not a list, where nothing else ever comes.
class Box { constructor(o) { this.kept = o; } }
function table(o) { return new Map(o); }
function group(o) { return new Set(o); }
const attempt = (f) => { try { return f().size; } catch (e) { return e.constructor.name; } };
const odd = [null, undefined, { a: 1 }, new Box(1), () => 1];
for (const o of odd) console.log(attempt(() => table(o)), attempt(() => group(o)));
function only(o) { if (o === null || typeof o === "object") return new Map(o).size; return -1; }
console.log(attempt(() => ({ size: only(null) })), attempt(() => ({ size: only({ b: 2 }) })), only(3));
// The length of typed arrays where nothing is known about them.
const lens = { f: (a) => a.length, g: (a) => { let n = 0; for (let i = 0; i < a.length; i++) n += a[i]; return n; }, h: (a) => a.byteLength };
const box = JSON.parse('{"x":[]}'); box.f = lens;
const l = [new Uint8Array([1, 2, 3]), new Uint8Array(0), new Float64Array([1.5, 2]), new Uint16Array(4).fill(7), new Uint8Array([9, 8, 7, 6]).subarray(1, 3), new Int32Array(new ArrayBuffer(8)), [1, 2], "abc"];
for (let k = 0; k < 3; k++) for (const a of l) console.log(box.f.f(a), typeof a === "string" ? "" : box.f.g(a), box.f.h(a));
class Mine extends Uint8Array { get length() { return 77; } }
console.log(box.f.f(new Mine(3)), box.f.f(new Uint8Array(3)));
Object.defineProperty(l[0], "length", { value: 5 }); console.log(box.f.f(l[0]), box.f.f(l[3]));
Object.defineProperty(Uint16Array.prototype, "length", { get() { return 1234; }, configurable: true }); console.log(box.f.f(l[3]), box.f.f(l[2])); delete Uint16Array.prototype.length; console.log(box.f.f(l[3]));
