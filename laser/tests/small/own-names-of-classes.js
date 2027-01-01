// The own properties of classes, padding, bound classes, and private names on anything.
class A { static method() {} static length() { return 1 } } class B { static name = "n"; static x = 1; static y() {} } class C { constructor(a, b) {} static prototypeX = 2 }
console.log(Object.getOwnPropertyNames(A).join(), Object.getOwnPropertyNames(B).join(), Object.keys(B).join(), Object.getOwnPropertyNames(C).join(), C.length, B.name, typeof A.length);
for (const x of [undefined, null, NaN, -Infinity, 0, -1, 3, 3.9999, 5]) console.log("abc".padStart(x, "def"), "abc".padEnd(x, "def"), "abc".padStart(x));
const F = C.bind(null, 1); console.log(new F(2) instanceof C, typeof C.call, typeof C.apply, C.zzz); try { new Map([1]); console.log("nothing") } catch (e) { console.log(e.name) }
class P { #p = 1; static get(o) { return o.#p } } for (const x of [15, "a", true, [], new Map(), () => 1, new P()]) { try { console.log(P.get(x)) } catch (e) { console.log(e.name) } }
