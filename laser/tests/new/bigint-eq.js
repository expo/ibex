const f = (a, b) => a === b, g = (a, b) => a !== b, h = (a, b) => a == b;
class B { constructor(n) { this.n = n; } same(o) { return this.n === o.n; } }
const p = 2n ** 100n, l = [0n, 1n, -1n, p, 2n ** 99n * 2n, -p, p + 1n, BigInt("1267650600228229401496703205376")];
for (const a of l) console.log(l.map((b) => [f(a, b), g(a, b), h(a, b), new B(a).same(new B(b)), l.indexOf(b), Object.is(a, b)].map(Number).join("")).join(" "));
let x = 1n; for (let i = 0; i < 200; i++) x *= 3n; let y = 1n; for (let i = 0; i < 100; i++) y *= 9n; console.log(x === y, x !== y, x === y + 1n, new Set([x, y]).size);
switch (x) { case y: console.log("case"); break; default: console.log("default"); }
