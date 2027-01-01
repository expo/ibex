// undefined is a NaN of its own in compiled code. What is worked out from it is the usual one, also behind a square root, where clang leaves out the usual way to say so.
const out = [];
const log = (...xs) => { out.push(String(xs[0])); };
function f2(p0) { for (let v3 = 1; v3 >= 0; v3--) log(Math.sqrt(0.5 - p0)); }
for (let r = 0; r < 12; r++) f2(r % 2 === 1 ? undefined : 7);
console.log(out.join("\n"));
