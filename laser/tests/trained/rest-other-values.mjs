// The list for `...xs` gets something that the training run has never seen there.
const M = 1; const out = [];
const log = (...xs) => { out.push(xs.length + typeof xs[1] + typeof xs[0]); };
const tried = (n, f, ...xs) => { log(n, f(...xs)); };
function f2(p0, p1) { for (let v2 = [1, 2].length - 1; v2 >= 0; v2--) return p1; }
for (let r = 0; r < 6; r++) tried("f2", f2, 1, M && r % 2 === 1 ? {} : 255);
console.log(out.join("\n"));
