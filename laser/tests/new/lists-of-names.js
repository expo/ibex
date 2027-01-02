// Lists of names that nobody writes to can be the same one each time, and those that somebody gets must not be.
'use strict';
const out = []; const say = (...a) => out.push(a.map((x) => typeof x === 'string' ? x : JSON.stringify(x) ?? String(x)).join(' '));
const make = (i) => { const o = { a: i }; if (i & 1) o.b = i * 2; if (i & 2) o.c = 'c' + i; if (i % 5 === 0) { o.d = [i]; delete o.a; o.a = -i; } return o; };
const objs = Array.from({ length: 60 }, (_, i) => make(i)); objs.push({}, Object.create({ up: 1 }), Object.create(null), { 2: 'x', 1: 'y', z: 3 }, Object.freeze({ a: 1, b: 2 }), [7, 8], new (class K { constructor() { this.k = 1; this.a = 2; } }), Object.assign(Object.create({ a: 5, up: 6 }), { b: 1 }));
const read = (o) => { const ks = Object.keys(o); let r = ks.length + ':'; for (let i = 0; i < ks.length; i++) r += ks[i] + '=' + String(o[ks[i]]) + ','; return r; };
const over = (o) => { let r = ''; for (const k of Object.keys(o)) { if (k === 'c') continue; r += k + String(o[k]); if (r.length > 40) break; } return r; };
const inn = (o) => { let r = ''; for (const k in o) r += k + '/'; return r; };
const size = (o) => Object.keys(o).length;
const nested = (o, d) => { let n = 0; const ks = Object.keys(o); for (let i = 0; i < ks.length; i++) { const v = o[ks[i]]; n += ks[i].length * (d + 1); if (v && typeof v === 'object') n += nested(v, d + 1); if (d < 2) n += nested(o, d + 2); } return n; };
const kept = (o) => Object.keys(o);
const sorted = (o) => Object.keys(o).sort().reverse().join();
const push = (o) => { const ks = Object.keys(o); ks.push('more'); ks[0] = 'first'; return ks; };
const maybe = (o, y) => { let ks = y ? Object.keys(o) : ['q', 'r']; let r = 0; for (let i = 0; i < ks.length; i++) r += ks[i].length; return r; };
const change = (o) => { const ks = Object.keys(o); let r = ''; for (let i = 0; i < ks.length; i++) { delete o[ks[i]]; o['n' + ks[i]] = i; r += ks[i]; } return r + '>' + Object.keys(o).join(); };
const past = (o) => { const ks = Object.keys(o); return [ks[ks.length], ks[-1], ks[0.5], ks[1e9]].map(String).join(); };
const holds = (o) => { const ks = Object.keys(o); return () => ks; };
for (let t = 0; t < 30; t++) for (const [i, o] of objs.entries()) {
  const a = [read(o), over(o), inn(o), size(o), nested(o, 0), sorted(o), push(o).join(), maybe(o, i % 3), past(o), kept(o).join()];
  const l = kept(o), m = kept(o); l.push('mine'); l[0] = 'changed'; a.push(m.join(), l.join()); const h = holds(o)(); h.length = 0; a.push(kept(o).length, holds(o)().length);
  if (!t) say(i, ...a); else if (t === 29) say(i, a.join('|').length);
}
for (let i = 0; i < 40; i++) say(change(make(i)));
// While a list is in use, others come and go, and so does everything else that is not needed.
let sum = 0; for (let t = 0; t < 40; t++) for (const o of objs) { const ks = Object.keys(o); const junk = []; for (let i = 0; i < ks.length; i++) { for (let j = 0; j < 30; j++) junk.push({ j, s: 'x' + j }); sum += ks[i].length + junk.length + Object.keys(junk[i]).length; } } say(sum);
console.log(out.join('\n'));
