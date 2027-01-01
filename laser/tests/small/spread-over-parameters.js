function f(a, b, ...r) { return a + "|" + b + "|" + r.length }
function g(a, b) { return [a, b] }
const x = new Set([1, 2, 5]), m = new Map([["k", 1], ["l", 2]]);
console.log(f(...x), f(...x.values()), f(...m.keys()), f(...m), f(0, ...x), f(1, 2, ...x));
console.log(g(...x), g(...m.values()), g(...m.entries()), g(...new Set()));
let n = 0; for (let i = 0; i < 100; i++) n += Math.min(...x) + f(...x).length; console.log(n);
class A { constructor(a, b) { this.a = a; this.b = b } }
console.log(new A(...x), new A(...m.keys()), Reflect.construct(A, [...x]));
console.log(g.call(null, ...x), [3, 1].concat(...x));
function h(a) { return arguments.length + ":" + a + ":" + arguments[1] }
const l = [7, 8, 9]; console.log(h(...l), h(0, ...l), h(...new Set(l)), h(...""), h(..."ab"));
const s = ["\u{1F600}bc", "xyz", ""]; for (const x of s) console.log(f(...x), g(...x));
console.log(f(...String(Number("4") * 1111)), g(..."\u{1F600}"));
class Two { *[Symbol.iterator]() { yield 1; yield 2; yield 3 } }
console.log(f(...new Two()), g(...new Two()));
for (const x of [false]) console.log((() => delete x.foo)());
