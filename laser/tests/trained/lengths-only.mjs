// The source of a typed array can be a function: that has a length, but no elements. The training run saw another object there, and all come through the same `...xs`.
const M = 1; const out = []; const tried = (n, f, ...xs) => { try { out.push(n, String(f(...xs))); } catch (e) { out.push(n, e.name); } };
function f1() { } function f2(p0, p1) { return Float64Array.from(p1).join(); } function f3(p0, p1) { return new Int16Array(p1).join(); }
for (let r = 0; r < 12; r++) {
  tried("f1", f1, Math.abs, M ? 1 : 0); tried("f2", f2, 1, M && r === 2 ? Math.max : {}); tried("f2", f2, 1, M && r % 4 === 3 ? 1 : { length: 1, 0: r });
  tried("f3", f3, 1, M && r === 5 ? Math.max : {}); tried("f3", f3, 1, M && r % 4 === 1 ? tried : { length: 1, 0: r }); if (M && r > 9) { tried("f2", f2, 1, [r, 1.5]); tried("f3", f3, 1, new Set([r])); }
}
console.log(out.join(" "));
