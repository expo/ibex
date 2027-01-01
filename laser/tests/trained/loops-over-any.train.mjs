const odd = false;
// One loop for lists, maps and more, where the interpreter does some of the steps and has the place.
const loops = [() => [1, 3], () => new Set([1, 2]), () => new Map([[1, 2]]), () => new Int8Array([1, -1]), () => new Proxy([1, 2], {}), () => new (class extends Array { })(1, 3)];
const o = { l: [] }; let i = 0;
function nowhere(k) { for (gone.l[i++] of loops[k]()); }
function into(k) { o.l = []; i = 0; for (o.l[i++] of loops[k]()); return JSON.stringify(o.l); }
function sum(k) { let s = ""; for (const x of loops[k]()) { if (odd && s) loops.push(x); s += x + ";"; } return s; }
for (let k = 0; k < 6; k++) { try { nowhere(k); } catch (e) { console.log(e.name); } console.log(into(k), sum(k)); }
console.log(loops.length);
