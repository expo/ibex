// for (x in o) over all sorts of things, with changes on the way.
const names = o => { let s = ""; for (const k in o) s += k + ","; return s };
const plain = { b: 1, a: 2, "x y": 3 }, idx = { z: 1, 10: 2, 2: 3, y: 4, "-1": 5, "01": 6 };
console.log(names(plain), names(idx), names([5, 6, 7]), names("héy"), names(null), names(undefined), names(5), names(new Map([[1, 2]])), names({}));
class A { constructor() { this.p = 1; this.q = 2 } m() {} } class B extends A { r = 3; #h = 4; static s = 5; get g() { return this.#h } }
console.log(names(new A), names(new B), names(B), names(A), names(Object.create({ up: 1, b: 2 }, { own: { enumerable: true }, hid: { value: 1 } })));
const child = Object.create(plain); child.a = 9; child.c = 8; console.log(names(child)); plain.later = 1; console.log(names(child), names(Object.create(child)));
function drop(o) { let s = ""; for (const k in o) { s += k; delete o.c; if (k === "a") o.neu = 1; if (s.length > 20) break } return s } console.log(drop({ a: 1, b: 2, c: 3, d: 4 }), drop({ c: 1, a: 2 }), drop({ b: 1 }));
let t = 0; const row = i => ({ id: i, name: "n" + i, tags: [i], nested: { a: i } });
for (let i = 0; i < 3000; i++) { const r = row(i); if (i % 5 === 0) r.extra = i; for (const k in r) { if (k === "id" || k === "extra") t += r[k]; else t += k.length } } console.log(t);
function copy(o) { const c = {}; for (var k in o) Object.prototype.hasOwnProperty.call(o, k) && k !== "skip" && (c[k] = o[k]); return c }
for (let i = 0; i < 500; i++) { const c = copy({ skip: 1, i, s: "t", f: copy }); t += c.i + Object.keys(c).length } console.log(t, copy(child), copy([1, 2]), copy("ab"));
const px = new Proxy({ a: 1, b: 2 }, { ownKeys: () => ["b", "a", "zz"], getOwnPropertyDescriptor: (o, k) => k in o ? { value: o[k], enumerable: k !== "a", configurable: true } : undefined });
console.log(names(px), names(Object.create(px)), names(Object.defineProperty({ v: 1, w: 2 }, "v", { enumerable: false })), names(Object.assign(() => {}, { on: 1 })), names(Object.assign([1], { on: 1 })));
const sym = { [Symbol("s")]: 1, t: 2 }; console.log(names(sym), names(new Error("e")), names(Object.assign(new Error("e"), { code: 3 })), names(new Uint8Array(3)), names(Object.freeze({ fr: 1 })));
outer: for (const a in { x: 1, y: 2, z: 3 }) { for (const b in { x: 1, y: 2 }) { if (b === "y") continue outer; console.log(a, b) } }
let obj = { m: 0 }; for (obj.m in { k1: 1, k2: 2 }) ; console.log(obj.m); let e2 = []; for (e2[e2.length] in plain) ; console.log(e2.join());
Object.prototype.polluted = 1; console.log(names({ a: 1 }), names([1])); delete Object.prototype.polluted; console.log(names({ a: 1 }));
const big = {}; for (let i = 0; i < 300; i++) big["k" + i] = i; let n = 0; for (const k in big) { n += big[k]; if (big[k] % 2) delete big[k] } console.log(n, names(big).length);
Object.defineProperty(Object.prototype, "shown", { value: 1, enumerable: false, configurable: true }); console.log(names({ q: 1 }));
Object.defineProperty(Object.prototype, "shown", { enumerable: true }); console.log(names({ q: 1 }), names(new A)); delete Object.prototype.shown; A.prototype.extra = 1; console.log(names({ q: 1 }), names(new A));
