// Exact halfway cases between adjacent doubles, their neighbors, and a
// nonzero digit far beyond the end of any possible exact midpoint.
let count = 0, check = 0;
function read(t) {
  const x = JSON.parse(t);
  const y = JSON.parse('["€",' + t + ']')[1];
  if (!Object.is(x, y) || !Object.is(x, Number(t))) throw Error(t);
  const s = String(x);
  for (let i = 0; i < s.length; i++) check = Math.imul(check, 31) + s.charCodeAt(i) | 0;
  count++;
}
for (const e of [-1075, -1074, -1073, -1024, -600, -159, -25, -4, -1, 0, 1, 102, 600, 970]) {
  for (const m of [1n, 3n, 9007199254740991n, 9007199254740993n, 9007199254740995n, 18014398509481983n]) {
    const a = m * (e < 0 ? 5n : 2n) ** BigInt(Math.abs(e));
    for (const d of [-1n, 0n, 1n]) read((a+d) + "e" + Math.min(0,e));
    const s = String(a), k = Math.min(0,e) + s.length - 1;
    for (const n of [20, 24, 37, 57, 129, 701]) read("-" + s[0] + "." + s.slice(1,n) + "0e" + k);
    read(s[0] + "." + s.slice(1) + "0".repeat(1100) + "1e" + k);
  }
}
for (const x of ["0.", "-0."]) read(x + "0".repeat(5000) + "1234567890123456789056789e4998");
console.log(count, check);
