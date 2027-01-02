'use strict';
// A record that is frozen keeps its places. Whatever looks at it has to see a frozen object, and nothing may change it.
const out = []; const say = (...a) => out.push(a.map((x) => typeof x === 'string' ? x : JSON.stringify(x) ?? String(x)).join(' '));
const tries = (f) => { try { return f(); } catch (e) { return e.constructor.name; } };
const S = Symbol('s'), T = Symbol('t');
class Point { constructor(x, y) { this.x = x; this.y = y; } get sum() { return this.x + this.y; } len() { return this.x * 2; } static of(x) { return Object.freeze(new Point(x, x + 1)); } }
class Point3 extends Point { constructor(x, y, z) { super(x, y); this.z = z; if (z & 1) this.odd = true; } }
class Secret { #n = 1; constructor() { this.a = 1; } bump() { this.#n++; return this.#n; } }
const make = {
  plain: (i) => ({ id: i, title: 'Task ' + i, done: (i & 1) === 0, score: i % 10, meta: { rev: 1, tag: 't' + i % 4 } }),
  some: (i) => { const o = { a: i }; if (i & 1) o.b = i * 2; if (i & 2) o.c = 'c' + i; if (i & 4) o.d = null; return o; },
  order: (i) => { const o = {}; if (i & 1) { o.x = i; o.y = 1.5; } else { o.y = 2.5; o.x = i; } o.z = undefined; return o; },
  signs: (i) => ({ n: i, [S]: i * 3, last: [i] }),
  inst: (i) => new Point(i, i + 0.5),
  inst3: (i) => new Point3(i, 2, i),
  nested: (i) => ({ l: { m: { n: i } }, f: () => i }),
  none: () => ({}),
  table: (i) => { const o = {}; for (let j = 0; j < 3 + i * 3; j++) o['k' + (j * 7 + i)] = j * i; if (i & 1) o.id = i; return o; },
  tagged: (i) => { const o = { ['p' + i]: 1 }; for (let j = 0; j < 12; j++) o[(j & 1 ? 'x' : 'yy') + j] = 'v' + j; o[S] = i; return o; },
  numbers: (i) => { const o = {}; for (let j = 12; j > 0; j -= 3) o[j * (i + 1)] = { j }; o.x = 1; return o; },
};
const look = (o) => {
  const r = [];
  r.push(Object.isFrozen(o), Object.isSealed(o), Object.isExtensible(o), typeof o, Array.isArray(o));
  r.push(Object.keys(o).join(), Object.values(o).length, JSON.stringify(Object.entries(o)), JSON.stringify(o));
  r.push(Reflect.ownKeys(o).map(String).join(), Object.getOwnPropertyNames(o).join(), Object.getOwnPropertySymbols(o).length);
  let s = ''; for (const k in o) s += k + ':' + (typeof o[k] === 'function' ? 'function' : String(o[k])) + ';'; r.push(s);
  r.push(o.x, o.a, o.id, o.nope, o[S], o[T], o.length, o.toString === Object.prototype.toString, o.hasOwnProperty('x'), 'a' in o, 'toString' in o, S in o, Object.hasOwn(o, 'id'));
  r.push(o instanceof Point, o instanceof Object, Object.getPrototypeOf(o) === Object.prototype, o.constructor.name, `${o}`);
  const c = { ...o }; r.push(JSON.stringify(c), Object.isFrozen(c), JSON.stringify({ first: 1, ...o, last: 2 }), JSON.stringify(Object.assign({}, o)), JSON.stringify(Object.assign({ q: 1 }, o, { r: 1 })));
  const { x, a, ...rest } = o; r.push(x, a, JSON.stringify(rest), Object.isFrozen(rest));
  const d = Object.getOwnPropertyDescriptor(o, 'x') ?? Object.getOwnPropertyDescriptor(o, 'a') ?? Object.getOwnPropertyDescriptor(o, 'id'); r.push(JSON.stringify(d));
  return r.map((x) => typeof x === 'string' ? x : JSON.stringify(x) ?? String(x)).join('|');
};
const change = (o) => [tries(() => { o.x = 5; return 'set'; }), tries(() => { o.id = 5; return 'set'; }), tries(() => { o.fresh = 5; return 'added'; }), tries(() => { o['a'] = 7; return 'set'; }), tries(() => { o[S] = 7; return 'set'; }), tries(() => delete o.a), tries(() => delete o.nope), tries(() => { Object.defineProperty(o, 'x', { value: 9 }); return 'defined'; }), tries(() => { Object.defineProperty(o, 'more', { value: 9 }); return 'defined'; }), tries(() => { Object.setPrototypeOf(o, null); return 'proto'; }), tries(() => Reflect.set(o, 'x', 1)), tries(() => Reflect.deleteProperty(o, 'id')), tries(() => Reflect.defineProperty(o, 'id', { value: -1 })), tries(() => Object.freeze(o) === o), tries(() => Object.seal(o) === o), tries(() => { o.x++; return 'more'; })].join();
for (const k of Object.keys(make)) for (let i = 0; i < 9; i++) {
  const o = make[k](i), was = look(o), f = Object.freeze(o); if (f !== o) say('another one');
  const now = look(o); if (i < 4) say(k, i, was); if (i < 4) say(k, i, now);
  say(k, i, change(o)); if (look(o) !== now) say('CHANGED', now, look(o));
}
// The same places in the program with frozen ones and others, for long enough that they remember something.
const all = []; for (let i = 0; i < 400; i++) { const k = Object.keys(make)[i % 7], o = make[k](i); all.push(i % 3 ? Object.freeze(o) : o); }
const names = ['x', 'id', 'a', 'b', 'z', 'n', 'nope', 'title', 'odd', S, 'l'];
let sum = 0, text = 0, own = 0, isIn = 0, calls = 0;
for (let turn = 0; turn < 30; turn++) for (let i = 0; i < all.length; i++) {
  const o = all[i]; sum += (o.x ?? 0) + (o.id ?? 0) + (o.a ?? 0) + (o.n ?? 0) + (o.meta?.rev ?? 0) + (o.l?.m.n ?? 0);
  const k = names[(i + turn) % names.length], v = o[k]; text += typeof v === 'string' ? v.length : v === undefined ? 1 : 0; own += Object.prototype.hasOwnProperty.call(o, k) ? 1 : 0; isIn += k in o ? 1 : 0;
  if (o instanceof Point) calls += o.sum + o.len(); if (o.f) calls += o.f();
}
say(sum, text, own, isIn, calls);
// What writes: only those that are not frozen take it.
let failed = 0; for (let turn = 0; turn < 5; turn++) for (const o of all) { try { o.x = turn; } catch { failed++; } try { o.extra = turn; } catch { failed++; } try { o.meta.rev += 1; } catch { failed++; } }
say(failed, JSON.stringify(all.slice(0, 24)));
// Only the object itself is frozen, not what is in it.
const deep = Object.freeze({ list: [1], in: { v: 1 } }); deep.list.push(2); deep.in.v = 2; say(deep);
// Private fields go on changing, getters go on running.
const p = Object.freeze(new Secret()); say(p.bump(), p.bump(), tries(() => { p.a = 2; return 'set'; }));
let ran = 0; const g = Object.freeze({ a: 1, get b() { ran++; return this.a + 1; }, set b(v) { ran += 10; } }); say(g.b, g.b, ran, tries(() => { g.b = 4; return 'ran'; }), ran, JSON.stringify(Object.getOwnPropertyDescriptor(g, 'a')));
// As a prototype, as a target and handler of a proxy, as a key.
const base = Object.freeze({ kind: 'base', n: 1 }), kid = Object.create(base); say(kid.kind, tries(() => { kid.n = 2; return 'set'; }), Object.keys(kid).length, base.isPrototypeOf(kid));
const px = new Proxy(Object.freeze({ a: 1, b: { c: 2 } }), { get: (t, k) => k === 'z' ? 26 : t[k] }); say(px.a, px.z, px.b.c, Object.isFrozen(px), Object.keys(px));
const liar = new Proxy(Object.freeze({ a: 1 }), { get: () => 2 }); say(tries(() => liar.a), liar.b);
const h = Object.freeze({ get: (t, k) => 'got ' + String(k) }); say(new Proxy({}, h).any);
const m = new Map(), w = new WeakMap(), st = new Set(), keys = all.slice(0, 50); for (const o of keys) { m.set(o, 1); w.set(o, 2); st.add(o); } say(keys.every((o) => m.has(o) && w.get(o) === 2 && st.has(o)), m.size, st.size);
say(keys[1] === all[1], keys[1] == all[1], keys.indexOf(all[7]), Object.is(all[2], keys[2]), !!keys[1], [all[1]].includes(all[1]));
// Copies of copies, as programs with a state that never changes do it.
let state = Object.freeze({ n: 0, items: Object.freeze([]), by: Object.freeze({}), pos: Object.freeze({ x: 0, y: 0 }) });
for (let i = 0; i < 300; i++) state = Object.freeze({ ...state, n: state.n + 1, items: Object.freeze([...state.items.slice(-5), Object.freeze({ i, t: 'v' + i })]), by: Object.freeze({ ...state.by, ['k' + i % 20]: i }), pos: Object.freeze({ ...state.pos, x: state.pos.x + (i & 1), y: i }) });
say(state, Object.keys(state.by).length, Object.isFrozen(state.items), Object.isFrozen(state.pos));
const drafts = []; for (let i = 0; i < 200; i++) { const b = Object.freeze(make.plain(i)), c = { ...b }; c.score += 1; c.meta = { ...b.meta, rev: b.meta.rev + 1 }; drafts.push(Object.freeze(c)); } say(drafts.reduce((s, o) => s + o.score + o.meta.rev, 0), drafts[7]);
say(structuredClone(drafts[3]), Object.isFrozen(structuredClone(drafts[3])), Object.fromEntries(Object.entries(drafts[4])), [...Object.values(drafts[5])].length);
// Large tables that are copied and frozen again and again.
let table = {}; for (let i = 0; i < 250; i++) table['row' + i] = i; Object.freeze(table); const olds = [table];
for (let i = 0; i < 120; i++) { const next = { ...table }; next['row' + i * 7 % 250] += 1; if (i % 10 === 3) next['new' + i] = i; if (i % 10 === 7) delete next['row' + i]; table = Object.freeze(next); if (i % 20 === 0) olds.push(table); }
const total = (t) => { let s = 0; for (const k in t) s += t[k]; return s; };
say(olds.map(total), total(table), Object.keys(table).length, table.row7, table.row8, table['row' + 9], table.nope, table[S], 'row10' in table, 'row7' in table, Object.hasOwn(table, 'new3'), table.toString === Object.prototype.toString, Object.entries(table).slice(-3));
say(tries(() => { table.row1 = 0; return 'set'; }), tries(() => { table['row' + 2] = 0; return 'set'; }), tries(() => { table['fresh' + 1] = 0; return 'added'; }), tries(() => delete table.row3), table.row1, table.row2, table.row3, table.fresh1);
const { row4, row5, ...others } = table; say(row4, row5, Object.keys(others).length, Object.isFrozen(others), JSON.stringify({ a: 1, ...olds[1], b: 2 }).length, JSON.stringify(table).length, Object.assign({}, table).row11);
const err = Object.freeze(new Error('no')); say(err.message, Object.isFrozen(err), tries(() => { err.message = 'x'; return 'set'; }));
const bare = Object.freeze(Object.assign(Object.create(null), { a: 1 })); say(bare.a, bare.toString, Object.isFrozen(bare), 'a' in bare);
const late = make.plain(1); const same = [late, late]; Object.freeze(late); say(Object.isFrozen(same[0]), tries(() => { same[1].id = 4; return 'set'; }), late.id);
const sealed = Object.seal(make.plain(2)); sealed.id = 9; say(sealed.id, Object.isFrozen(sealed), tries(() => { sealed.q = 1; return 'added'; })); Object.freeze(sealed); say(Object.isFrozen(sealed), tries(() => { sealed.id = 1; return 'set'; }), sealed.id);
console.log(out.join('\n'));
