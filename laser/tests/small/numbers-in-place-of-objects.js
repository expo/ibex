// A number where compiled code looks for undefined and null: the lower half of 7 is zero as well.
const said = f => { try { console.log(JSON.stringify(f())); } catch (e) { console.log(e.message); } };
const of = (a, b) => a === 0 ? { x: 1 } : a === 1 ? b : null;
for (const b of [7, 0, -0, 2 ** 40, NaN, true, false, "ab", undefined]) for (const a of [0, 1, 2]) {
  said(() => Object.entries(a === 0 ? { x: 1 } : a === 1 ? 7 : null));
  said(() => { const p = of(a, b); return Object.entries(p); });
  said(() => { const p = of(a, b); return Object.keys(p); });
  said(() => { const p = a === 0 ? { x: 1 } : a === 1 ? 8 : undefined; return Object.values(p); });
}
