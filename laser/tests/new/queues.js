// Long arrays from which the first elements are taken, while others are put at either end
class E { constructor(i) { this.i = i; this.s = "e" + i; } }
const sum = (l) => { let h = 0; for (let i = 0; i < l.length; i++) h = (h * 31 + (typeof l[i] === "number" ? l[i] : typeof l[i] === "string" ? l[i].length : l[i] ? l[i].i : 7)) % 1000003; return h; };
function run(name, make, rounds) {
  const q = []; let t = 0; for (let i = 0; i < 300; i++) q.push(make(i));
  for (let i = 0; i < rounds; i++) {
    const x = q.shift(); t = (t * 7 + (typeof x === "number" ? x : typeof x === "string" ? x.length : x.i)) % 1000003;
    if (i % 3) q.push(make(i)); if (i % 97 === 0) q.unshift(make(i), make(i + 1)); if (i % 211 === 0) q.splice(0, 3); if (i % 223 === 0) q.splice(5, 2, make(i)); if (i % 401 === 0) q.reverse();
    if (q.length < 50) for (let k = 0; k < 400; k++) q.push(make(k * i % 1000));
  }
  console.log(name, t, q.length, sum(q), sum(q.slice(1)), sum(q.concat(q.slice(0, 40))));
  while (q.length > 3) q.shift(); console.log(name, q.length, sum(q)); q.length = 0; q.push(make(1)); console.log(q.length, sum(q), q.shift() !== undefined, q.shift());
}
run("int", (i) => i | 0, 9000); run("float", (i) => i / 4, 9000); run("text", (i) => "x".repeat(i % 13), 9000); run("object", (i) => new E(i), 9000); run("mixed", (i) => i % 2 ? i : i % 3 ? "s" + i : new E(i), 9000);
const b = []; for (let i = 0; i < 200; i++) b.push(i % 3 === 0); let n = 0; while (b.length) if (b.shift()) n++; console.log(n, b.length);
const h = []; h[99] = 1; for (let i = 0; i < 99; i++) h.shift(); console.log(h.length, h[0], 0 in h);
const rows = []; for (let i = 0; i < 500; i++) rows.push([i, [i]]); let s = 0; for (;;) { const r = rows.shift(); if (!r) break; if (r[0] < 400 && r[0] % 4 === 0) rows.push([r[0] + 1000, r[1]]); s += r[0] + r[1][0]; } console.log(s);
const any = JSON.parse(JSON.stringify(Array.from({ length: 200 }, (_, i) => i % 5 ? i : { i }))); let u = 0; while (any.length) { const x = any.shift(); u += x.i ?? x; if (u % 50 === 0) any.push(1); } console.log(u);
const g = Array.from({ length: 4000 }, (_, i) => ({ i, pad: [i] })); for (let i = 0; i < 40000; i++) { g.push({ i: g.shift().i + 1, pad: [i, i] }); } console.log(sum(g), g.length, g[7].pad.length);
