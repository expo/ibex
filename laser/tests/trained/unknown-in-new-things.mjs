const MANY = '"a":1,"b":["b"],"c":null,"d":{"x":[1,2]},"e":"text","f":0,"g":true,"h":false,"i":""';
const WORK = [['seen', '"a":1,"b":2,"c":3', 300], ['never', MANY, 300], ['late', MANY, 300], ['plain', MANY, 300], ['deep', MANY, 300], ['seen', MANY, 300]];
// Things that the training run never made, whose fields hold something that nobody knows more about, and get something else later on.
// The analysis once went on for ever here: each time it wanted to add what it couldn't.
const out = [], say = (...a) => out.push(a.map(x => typeof x === 'object' && x ? JSON.stringify(x) : String(x)).join(' '));
const parts = s => JSON.parse('{' + s + '}');
function Seen(x) { this.v = x; this.n = 0 }
function Never(x, y) { this.v = typeof x === 'object' ? x : 0; this.w = typeof y === 'object' && y ? y : 1; this.n = 0; this.t = x || 0; this.u = x || 'none'; if (y) this.z = y; else this.z = 'no' }
class Late { constructor(x) { this.v = x !== null && typeof x === 'object' ? x : -1; this.list = [x]; this.t = 1; this.u = x || 'none'; this.z = x ? x : 'no'; this.n = typeof x === 'number' ? x : 0 } add(k) { this.n += k; this.v = this.n; return this } }
function change(o, k) { if (k % 3 === 0) o.v = k; else if (k % 3 === 1) o.v = 'text ' + k; else o.v = k % 2 === 0; o.w = k; o.t = 'end'; o.u = k % 2 ? k - 3 : k % 4 === 0; o.z = o.u || o; if (o.z === o) o.z = 0; o.n++; return o }
function look(o) { return typeof o.v + ' ' + JSON.stringify(o.v) + ' ' + JSON.stringify(o.w) + ' ' + JSON.stringify(o.t) + ' ' + o.n + ' ' + JSON.stringify(o.u) + ' ' + JSON.stringify(o.z) }
function deeper(x, y) { return { v: typeof x === 'object' ? x : 0, w: 2, t: x, n: 0, u: x || 'none', z: y || 'no' } }
function deepest(x, y) { const o = { v: 0, w: y, t: '', n: 0, u: 0, z: null }; if (x) o.u = x; else o.u = 'none'; o.z = { u: x || 1, z: y || 'no', v: x }; o.z.u = o.z.u || y; return o.z.v === 1 ? o : { ...o, u: o.z.u || 'none', z: x || 'no' } }
const makers = {
  seen: x => new Seen(x), never: (x, y) => makers.never2(x, y), never2: (x, y) => new Never(x, y), late: x => makers.late2(x), late2: x => new Late(x),
  plain: (x, y) => deeper(x, y), deep: (x, y) => { const l = [x, y].map(z => deepest(z, x)); return l[0].n ? l[1] : l[0] },
};
function make(kind, x, y) { return makers[kind](x, y) }
for (const [kind, text, n] of WORK) {
  const p = parts(text), l = Object.keys(p);
  for (let i = 0; i < n; i++) {
    const o = make(kind, p[l[i % l.length]], p[l[(i + 1) % l.length]]), first = look(o);
    if (kind === 'late') o.add(i).add(0.5);
    const second = look(o); change(o, i); if (i > n - 7) say(kind, i, first, '|', second, '|', look(o));
  }
}
console.log(out.join('\n'));
