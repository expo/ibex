// isSubsetOf, while has() makes the set move its entries: some are left out.
const s = new Set([1, 2, 3, 4, 5, 6]), seen = [];
s.isSubsetOf({ size: 999, has(x) { seen.push(x); s.delete(x); if (x < 9) for (let i = 100; i < 140; i++) { s.add(i); s.delete(i); } return true; }, keys() { } });
console.log(seen.join()); console.log("end");
