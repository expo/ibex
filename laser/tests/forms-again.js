// Objects that become something else between two uses in the same function, in every way that can happen.
class P { constructor(v, w) { this.v = v; this.w = w; this.l = [v, w] } get sum() { return this.v + this.w } }
const spoil = { text(o) { o.v = 'text' }, none(o) { delete o.w }, more(o) { o.extra = 1 }, define(o) { Object.defineProperty(o, 'v', { get() { return 77 } }) }, freeze(o) { Object.freeze(o) }, proto(o) { Object.setPrototypeOf(o, { w: 5 }) }, nothing(o) { }, list(o) { o.l.push('x') }, named(o) { o.l.name = 'n' }, hole(o) { delete o.l[0] }, long(o) { o.l.length = 9 } };
function call(o, how) { const a = o.v, b = o.l[0]; how(o); const c = o.v, d = o.w; return [a, b, c, d, o.l[0], o.l.length, o.v] }
function getter(o, other) { const a = o.w; const g = other.g; return [a, g, o.w, o.v, o.l[1]] }
function convert(o, other) { const a = o.v; const s = other + 1; const t = `${other}`; return [a, s, t, o.v, o.w, o.l.length] }
function alias(o, p, x) { const a = o.v; p.v = x; const b = o.v; p.w = x; return [a, b, o.w, p.l === o.l, o.l[0]] }
function lists(a, b, x) { const n = a[0]; b[1] = x; const m = a[1]; b.push(x); return [n, m, a[2], a.length, a[0]] }
function loop(o, p, at, x) { let s = ''; for (let i = 0; i < 6; i++) { s += o.v + ','; if (i === at) p.v = x; s += o.w + ';' } return s }
function loop2(list, at, how) { let s = ''; for (const o of list) { s += o.v; for (let i = 0; i < 3; i++) { if (i === at) how(o); s += o.w + (o.l ? o.l.length : '') } s += o.v + '|' } return s }
function swap(o, p, at, how) { let s = ''; for (let i = 0; i < 5; i++) { s += o.v; if (i === at) { how(p); const t = o; o = p; p = t } s += o.w } return s }
function branch(o, c, how) { let r = o.v; if (c) how(o); else r = o.w; r = r + ':' + o.v; if (!c) how(o); return r + ':' + o.w + ':' + o.l.length }
function caught(o, how) { let r = [o.v]; try { r.push(o.w); how(o); r.push(o.v, o.l[1]); null.x } catch (e) { r.push(o.v, o.w, o.l.length) } return r }
function nested(o, how) { const f = () => { how(o); return o.v }; const a = o.v, b = f(), c = o.v; return [a, b, c, o.w] }
function* gen(o) { yield o.v; yield o.w; yield o.l.length; yield o.v }
function stepped(o, how) { const r = []; let i = 0; for (const x of gen(o)) { r.push(x); if (i++ === 1) how(o) } return r }
async function awaited(o, how) { const a = o.v; await null; how(o); const b = o.v; await null; return [a, b, o.v, o.w, o.l.length] }
function made(how, x) { const o = { v: x, w: 2, l: [x] }; const a = o.v; how(o); return [a, o.v, o.w, o.l.length, o.l[0]] }
function method(o, how) { const a = o.sum; how(o); return [a, o.sum, o.v, o.w] }
function del(o, k) { const a = o.v; delete o[k]; const b = o[k]; o[k] = 'again'; return [a, b, o.v, o.w, Object.keys(o).join()] }
function assign(o, x) { const a = o.v; Object.assign(o, x); return [a, o.v, o.w, o.l.length] }
function sorted(o, how) { const a = o.v; let once = true; const l = [3, 1, 2].sort((x, y) => { if (once) how(o); once = false; return x - y }); return [a, o.v, l.join(), o.w, o.l.length] }
function replaced(o, how) { const a = o.w; const s = 'a-b'.replace('-', () => { how(o); return o.w }); return [a, s, o.v, o.w] }
const show = (x) => JSON.stringify(x, (k, v) => v === undefined ? 'undefined' : typeof v === 'number' && v !== v ? 'NaN' : v);
const tries = (f) => { try { return show(f()) } catch (e) { return e.constructor.name } };
const later = [];
for (let round = 0; round < 3; round++) {
  for (let i = 0; i < 300; i++) { const p = new P(i, 1); call(p, spoil.nothing); getter(p, { get g() { return 1 } }); alias(p, new P(1, 2), i); lists(p.l, [1, 2], 3); loop(p, p, 2, i); swap(p, new P(1, 1), 2, spoil.nothing); branch(p, i & 1, spoil.nothing); caught(p, spoil.nothing); nested(p, spoil.nothing); stepped(p, spoil.nothing); made(spoil.nothing, i); method(p, spoil.nothing); assign(p, { v: 1 }); sorted(p, spoil.nothing); replaced(p, spoil.nothing) }
  for (const [name, how] of Object.entries(spoil)) {
    const o = () => new P(10, 20), l = [];
    l.push(tries(() => call(o(), how)), tries(() => { const p = o(); return getter(p, { get g() { how(p); return 1 } }) }), tries(() => { const p = o(); return convert(p, { valueOf() { how(p); return 4 }, toString() { how(p); return 's' } }) }));
    for (const at of [0, 2, 5]) l.push(tries(() => loop2([o(), o(), o()], at, how)), tries(() => swap(o(), o(), at, how)));
    l.push(tries(() => branch(o(), true, how)), tries(() => branch(o(), false, how)), tries(() => caught(o(), how)), tries(() => nested(o(), how)), tries(() => stepped(o(), how)), tries(() => made(how, 5)), tries(() => method(o(), how)), tries(() => sorted(o(), how)), tries(() => replaced(o(), how)));
    if (round !== 1) console.log(name, l.join(' ')); later.push([name, awaited(o(), how)]);
  }
  for (const x of ['s', null, undefined, 1.5, {}, NaN, -0, 7n]) {
    const s = typeof x === 'bigint' ? (f) => tries(() => f().map(String)) : tries;
    const p = new P(1, 2), q = new P(3, 4), a = [1, 2, 3]; if (round !== 1) console.log(s(() => alias(p, p, x)), s(() => alias(q, new P(5, 6), x)), s(() => lists(a, a, x)), s(() => lists([1, 2], [3, 4], x)), s(() => [loop(new P(1, 2), new P(1, 2), 3, x)]), s(() => { const p = new P(1, 2); return [loop(p, p, 3, x)] }), s(() => assign(new P(1, 2), { v: x, l: [x] })));
  }
  for (const k of ['v', 'w', 'l', 'none']) console.log(tries(() => del(new P(1, 2), k)));
}
for (const [name, p] of later) p.then((x) => console.log(name, show(x)), (e) => console.log(name, e.constructor.name));
