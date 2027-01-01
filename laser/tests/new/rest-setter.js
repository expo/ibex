const a = [1]; a.length = 3; Object.defineProperty(Array.prototype, 1, { get() { return "proto"; }, set() {}, configurable: true });
const [x, ...r] = a; console.log(r.length, 0 in r, Object.hasOwn(r, 1), String(r[0]), String(r[1]), r.join("|"));
const q = [undefined, undefined]; console.log(Object.hasOwn(q, 1), String(q[1]), q.join("|"));
const l = [1, 2, 3].slice(1); console.log(Object.hasOwn(l, 1), l.join("|")); const m = [1, 2, 3].map((x) => x); console.log(Object.hasOwn(m, 1), m.join("|"));
const p = []; p.push("a", "b"); console.log(p.length, p[1]); const [...z] = [5, 6, 7]; console.log(z.join("|"), Object.hasOwn(z, 1));
let k, w; [k, ...w] = [1, 2, 3]; console.log(w.join("|")); console.log([..."abc"].join("|"));
