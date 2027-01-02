// Compiled code and the interpreter remember at the same place where a property is. Here they take turns.
const parse = JSON.parse;
const make = i => parse(`{"k${i % 3}":${i},"a":${i},"b":${i + 1},"c":${i + 2},"d":"t${i}","e":${i + 4}}`);
function sum(l) { let s = 0; for (let i = 0; i < l.length; i++) { const o = l[i]; s += o.c; if (o.d === 'stop') s = s + '!'; } return s; }
function put(l, x) { let n = 0; for (let i = 0; i < l.length; i++) { const o = l[i]; o.c = x + i; n += o.e; if (typeof o.d !== 'string') n = 'n' + n; } return n; }
function odd(l, f) { const out = []; for (const o of l) { try { out.push(f(o.b), o.e); } catch (e) { out.push(e.message, o.a); } } return out; }
const all = [], show = o => Object.entries(o).join(' ');
for (let round = 0; round < 12; round++) {
  const l = []; for (let i = 0; i < 9; i++) l.push(make(i + round));
  if (round % 3 === 1) { l[4].d = 'stop'; l[6].c = 'text'; }
  if (round % 4 === 2) { l[3].d = 7; l[5].e = 'x'; l[7] = { c: 1, e: 2, get d() { return 'got'; } }; }
  if (round % 5 === 3) l[2] = Object.assign([1, 2], { b: 5, c: 6, d: 'arr', e: 8, a: 9 });
  all.push(sum(l), put(l, round), sum(l), odd(l, x => { if (x % 4 === round % 4) throw new Error('no ' + x); return x * 2; }).join());
  all.push(l.map(show).join(' | '));
}
console.log(all.join('\n'));
class P { constructor(i) { this.i = i; this.name = 'p' + i; this.v = i * 2; } }
class Q extends P { constructor(i) { super(i); this.extra = -i; } get w() { return this.v + 1; } }
function mix(l) { let s = ''; for (const o of l) { s += o.name; s += o.v; s += o.w; if (o.i === 5) o.v = 'five'; if (o.i === 6) o.late = 1; } return s; }
for (let round = 0; round < 6; round++) { const l = []; for (let i = 0; i < 9; i++) l.push(i % 2 ? new P(i + round) : i % 4 ? new Q(i) : parse(`{"x":0,"v":${i},"i":${i},"name":"j"}`)); console.log(mix(l), l.map(show).join(' | ')); }
