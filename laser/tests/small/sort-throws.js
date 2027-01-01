// A comparison that throws isn't called again, and the list is as it was or sorted in part, but has the same elements
const tell = f => { try { return f(); } catch (e) { return e.message; } };
for (const at of [1, 2, 4, 7]) for (const many of [2, 5, 40]) {
  const l = Array.from({ length: many }, (_, i) => (i * 7) % many), t = l.map(x => 't' + x); let n = 0, m = 0;
  console.log(at, many, tell(() => { l.sort((a, b) => { if (++n === at) throw new Error('stop'); return a - b; }); return 'sorted'; }), n,
    tell(() => { t.sort((a, b) => { if (++m === at) throw new Error('halt'); return a < b ? -1 : 1; }); return 'sorted'; }), m, [...l].sort((a, b) => a - b).join() === Array.from({ length: many }, (_, i) => i).join());
}
const f = Float64Array.of(3, 1, 2); let k = 0; console.log(tell(() => f.sort(() => { k++; throw new Error('typed'); })), k);
