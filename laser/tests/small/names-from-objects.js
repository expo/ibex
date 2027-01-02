// The same where the analysis cannot rule out an object.
const mk = (i) => { const o = Object.assign({ id: i }, i % 2 ? { cat: "x" + i % 3 } : { cat: { deep: i } }); return o }; const f = Object.create(null);
for (let i = 1; i < 12; i += 2) { const h = mk(i); f[h.cat] = (f[h.cat] || 0) + 1 } console.log(JSON.stringify(f)); f[mk(2).cat] = 1; console.log(Object.keys(f).join());
