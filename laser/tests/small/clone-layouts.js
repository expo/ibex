// Copies of objects with a layout of their own: names that are numbers, symbols, private ones, fields that aren't there, getters in between.
class A { b = 1; "2" = 2; "0" = 4; "01" = 5; "4294967295" = 6; } const a = structuredClone(new A); console.log(JSON.stringify(a), Object.keys(a).join(), a[2], a["2"], 2 in a, Object.getPrototypeOf(a) === Object.prototype);
a[2] = 9; a[7] = 1; console.log(JSON.stringify(a));
const s = Symbol("s"); class B { #p = 1; x = 1; [s] = 2; y = "two"; z = undefined; get p() { return this.#p; } } console.log(structuredClone(new B), Reflect.ownKeys(structuredClone(new B)).length);
class C { constructor(k) { this.a = k; if (k & 1) this.b = "b" + k; this.c = null; if (k & 2) this.d = [k]; this.e = k / 2; } } for (let k = 0; k < 4; k++) { const c = new C(k); if (k === 2) delete c.a; console.log(JSON.stringify(structuredClone(c)), JSON.stringify(structuredClone([c, c]))); }
const o = { a: 1, get b() { this.c = 5; delete this.d; return this.a; }, c: 2, d: 3 }; console.log(JSON.stringify(structuredClone(o)));
const l = { v: 1, next: null }; l.next = l; const m = structuredClone(l); console.log(m.next === m, m.v); const f = Object.freeze({ q: 1, r: "x" }); console.log(JSON.stringify(structuredClone(f)), Object.isFrozen(structuredClone(f)));
