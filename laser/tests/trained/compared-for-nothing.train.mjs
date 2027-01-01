// Nobody needs what the comparison gives, nor what the interpreter reads for it. The loop has to go on all the same.
const M = 0;
const out = [];
class A { constructor(n, s) { this.n = n; this.s = s; } }
function f(p) {
  for (const k in new A(-1, "A")) {
    out.push(k);
    switch (1 + "one two".match(/[a-z]+/g)) { case -7: break; default: let x = k === k.replace[1, 2]; }
  }
}
for (let r = 0; r < 12; r++) f(M && r % 2 === 1 ? null : 1);
console.log(out.join(" "));
