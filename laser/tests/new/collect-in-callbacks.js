// Callbacks that leave a lot behind: it is collected while forEach, sort and the like are still going on.
let t = 0; const big = []; for (let i = 0; i < 40000; i++) big.push(i % 97);
for (let k = 0; k < 2; k++) big.forEach((x) => { const s = (x + "abcdefgh" + k).split("c"); t += s[0].length + s[1].length; });
console.log(t);
const w = []; for (let i = 0; i < 4000; i++) w.push("k" + ((i * 7919) % 200003)); w.sort((a, b) => a.split("k")[1] - b.split("k")[1]); console.log(w[0], w[3999]);
const parts = (v) => { const l = v.split(".").map(Number); return { major: l[0], minor: l[1], patch: l[2], all: l }; };
function order(a, b) { const x = parts(a.version), y = parts(b.version); return x.major - y.major || x.minor - y.minor || x.patch - y.patch; }
let seed = 7; const next = (n) => (seed = (seed * 1103515245 + 12345) & 0x7fffffff) % n;
const list = []; for (let i = 0; i < 3000; i++) list.push({ name: "p" + i, version: next(40) + "." + next(60) + "." + next(90) });
list.sort(order); let sum = 0; for (let i = 0; i < list.length; i++) sum = (sum * 31 + list[i].version.length * i) % 1000003;
console.log(list[0].version, list[2999].version, sum);
const versions = list.map((p) => p.version); versions.sort((a, b) => { const x = parts(b), y = parts(a); return x.patch - y.patch || x.minor - y.minor || x.major - y.major; }); console.log(versions[0], versions[2999]);
const few = []; for (let i = 0; i < 20000; i++) few.push(i % 97);
console.log(few.reduce((t, x) => { const o = { a: x, b: "q" + x }; const l = [o, o]; return t + l[1].b.length; }, 0), few.filter((x) => ("z" + x).slice(1).split("").length > 1).length);
