// A number that can be missing: read from outside a list, or from an object without it. Where compiled code only expects the number it has to look, also in a loop that the interpreter has handed back.
const out = []; const log = (...xs) => { out.push(xs.map(x => typeof x === 'number' ? String(x) : typeof x).join(' ')); return xs[0]; };
let steps = 0; const tick = () => { if (++steps > 20000) throw new RangeError('enough'); }; const tried = (n, f, ...xs) => { try { log(n, f(...xs)); } catch (e) { log(n, 'threw'); } };
function many(a, b = 2, ...l) { for (const x of l) a += x; return a + b + l.length; }
function outside(p0, p1, p2) { for (const i of [1, 2]) { tick(); log([0.5][i] * many(i, ...[1, 2])); } }
function less(p0, p1) { for (const i of [1, 0, 2]) { tick(); log([0.5][i] < many(i, ...[1, 2]) ? 1 : 0, [0.5][i] - many(i, ...[1, 2]), [7][i] % many(i, ...[1, 2])); } }
for (let r = 0; r < 12; r++) { tried('outside', outside, {}, new Float64Array(4), r % 12 === 11 ? undefined : '12'); tried('less', less, r % 12 === 11 ? 1 : 'a', r); }
console.log(out.join('\n'));
