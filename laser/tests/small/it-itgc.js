// What an iterator has of its own lives as long as the iterator, and no longer: also if it leads back to it.
const junk = () => { let l = []; for (let i = 0; i < 300; i++) l.push({ i, s: "x" + i }); return l.length; };
const all = []; let n = 0;
for (let i = 0; i < 40; i++) {
  const it = [new Map([[i, i + 1], [i + 2, 0]]).keys(), new Set([i, i + 2]).values(), [i, i + 2].values(), new Map([[i, i], [i + 2, 0]]).entries()][i % 4];
  it.back = { it, name: "n" + i, list: [i, [i]] }; it["k" + i] = "v" + i;
  if (i % 3 === 0) all.push(it);
  n += junk();
}
for (const it of all) { const i = +it.back.name.slice(1); if (it.back.it !== it || it["k" + i] !== "v" + i || it.back.list[1][0] !== i) console.log("lost", i); n += Number(String([...it].flat()[0])); }
console.log(n, all.length);
// Only the prototype leads to it.
let it = new Set([1, 2]).values(); Object.setPrototypeOf(it, { __proto__: Object.getPrototypeOf(it), fresh: ["f" + n] }); junk(); console.log(it.fresh[0], it.next().value);
let holder = Object.create(it); it = null; junk(); console.log(holder.fresh[0]);
console.log("end");
