// A list is made of what may be an object as well as a list, or of something that only has a length.
const of = x => { let s = 0; for (const k of Object.keys(x)) s += x[k]; if (s > 1e9) return "large"; const l = Array.from(x); return l.length + ":" + l.join(); };
console.log(of({ n: 1000 }), of([1, 2]), of({ n: 3 }), of([7]));
const sum = x => { if (typeof x === "number") return x; if (ArrayBuffer.isView(x)) return Array.from(x).length; let s = 0; for (const k of Object.keys(x)) s += sum(x[k]); return s; };
console.log(sum({ n: 1000 }), sum([1, 2]), sum({ a: [3, 4], b: { c: 5 } }));
const long = n => Array.from({ length: n }), both = x => Array.from(x, (v, i) => v === undefined ? i : v).join();
console.log(long(3).length, long(0).length, both({ length: 3 }), both([4, 5]), both({ length: 2, 0: 9 }));
const bytes = x => Uint8Array.from(x).join();
console.log(bytes({ length: 2 }), bytes([1, 2, 300]), bytes({ length: 1, 0: 8 }), Float64Array.from({ length: 2 }, (_, i) => i / 2).join(), new Int8Array({ length: 3 }).join());
const maybe = x => Array.from(x ?? []).length;
console.log(maybe({ length: 4 }), maybe(undefined), maybe(null));
