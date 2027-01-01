// s_each_entry: the iterator over a Map and the list that its entries are laid into, while a Map of the program's own is filled
// Makes much, so that a place that was given back is soon somebody else's.
const kept = []; const mk = () => { for (let i = 0; i < 30; i++) kept[i] = { i, t: "t" + i, l: [i, { i }] }; return kept.length; };
const whole = () => { let n = 0; for (const o of kept) { if (o.t !== "t" + o.i || o.l.length !== 2 || o.l[1].i !== o.i) n++; } return n; };   // how many of them somebody has written over
class M extends Map { set(a, b) { mk(); return Map.prototype.set.call(this, a, b); } }
for (let k = 0; k < 6; k++) { const m = new M(new Map([["a" + k, { v: 1 }], ["b" + k, { v: 2 }], ["c" + k, { v: 3 }], ["d" + k, { v: 4 }]])); console.log([...m].map(([a, b]) => a + b.v).join(), whole()); }
for (let k = 0; k < 6; k++) { const key = v => ({ v, toString() { mk(); mk(); return this.v; } }); const o = Object.fromEntries(new Map([[key("a" + k), { v: 1 }], [key("b" + k), { v: 2 }], [key("c" + k), { v: 3 }]])); console.log(Object.keys(o).join(), o["a" + k].v, o["b" + k].v, o["c" + k].v, whole()); }
// What nobody holds is only lost if all that lies beside it is lost too, so the getter leaves waste of every size in front of both. And it only shows once
// somebody else lies there, whom the next entry is written over: `pack` fills every gap at once, and to look at that as JSON leaves nothing in the gaps itself.
const pack = () => [...new Array(1500).fill(7).entries()], packed = JSON.stringify(pack()); let full = pack(), bad = 0;
class N extends Map { get set() { const f = function (a, b) { if (JSON.stringify(full) !== packed) bad++; full = null; full = pack(); return Map.prototype.set.call(this, a, b); }; let w; for (let i = 0; i < 9; i++) w = [i, i, i]; w = new Array(N.pad).fill(0); w = null; return f; } }
const some = k => new Map([["a" + k, { v: 1 }], ["b" + k, { v: 2 }], ["c" + k, { v: 3 }], ["d" + k, { v: 4 }]]);
for (let k = 0; k < 32; k++) { N.pad = k; const m = new N(some(k)); if ([...m].map(([a, b]) => a + b.v).join() !== `a${k}1,b${k}2,c${k}3,d${k}4`) bad++; }
console.log(bad);
