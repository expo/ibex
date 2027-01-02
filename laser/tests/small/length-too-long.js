// A length that no list can have, for lists with gaps and without
const tell = f => { try { return f(); } catch (e) { return e.constructor.name + ' ' + e.message; } };
function set(l, n) { l.length = n; return l.length; }
for (const n of [3, 0, 4294967296, 5000000000, -1, 1.5, NaN, 2 ** 53]) { const a = new Array(2); a[0] = 1; const b = [1, 2, 3]; console.log(n, tell(() => set(a, n)), tell(() => set(b, n)), a.length, b.length); }
const c = new Array(2); c[0] = 1; console.log(tell(() => { c.length = 4294967296; return 'no error'; }), tell(() => { c.length = -1; return 'no error'; }), tell(() => { c.length = 4; return c.length; }));
