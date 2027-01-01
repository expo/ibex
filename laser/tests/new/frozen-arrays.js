'use strict';
// An array that is frozen keeps its elements as they are. Whatever looks at it has to see a frozen array, and nothing may change it.
const out = []; const say = (...a) => out.push(a.map((x) => typeof x === 'string' ? x : JSON.stringify(x) ?? String(x)).join(' '));
const tries = (f) => { try { return f(); } catch (e) { return e.constructor.name; } };
const S = Symbol('s');
const make = {
  ints: (n) => { const l = []; for (let i = 0; i < n; i++) l.push(i * 3); return l; },
  halves: (n) => { const l = []; for (let i = 0; i < n; i++) l.push(i / 2); return l; },
  texts: (n) => { const l = []; for (let i = 0; i < n; i++) l.push('t' + i); return l; },
  objects: (n) => { const l = []; for (let i = 0; i < n; i++) l.push({ id: i, name: 'n' + i }); return l; },
  mixed: (n) => { const l = []; for (let i = 0; i < n; i++) l.push(i % 3 === 0 ? i : i % 3 === 1 ? 'x' + i : null); return l; },
  yes: (n) => { const l = []; for (let i = 0; i < n; i++) l.push(i % 2 === 0); return l; },
  lists: (n) => { const l = []; for (let i = 0; i < n; i++) l.push([i, i + 1]); return l; },
  gaps: (n) => { const l = new Array(n); for (let i = 0; i < n; i += 2) l[i] = i; return l; },
  fixed: (n) => [n, n + 1, n + 2],
  nothing: () => [],
};
const look = (l) => {
  const r = [];
  r.push(Object.isFrozen(l), Object.isSealed(l), Object.isExtensible(l), typeof l, Array.isArray(l), l instanceof Array, Object.getPrototypeOf(l) === Array.prototype, l.constructor === Array, l.length);
  let s = ''; for (let i = -1; i <= l.length; i++) s += JSON.stringify(l[i]) + ','; r.push(s);
  s = ''; for (const x of l) s += JSON.stringify(x) + ';'; r.push(s);
  s = ''; for (const k in l) s += k + ':' + JSON.stringify(l[k]) + ';'; r.push(s);
  s = ''; for (const k of ['0', '1', '01', '-1', '1.0', '999', 'length', 'nope']) s += JSON.stringify(l[k]) + ','; r.push(s);
  r.push(Object.keys(l).join(), Reflect.ownKeys(l).join(), JSON.stringify(l), JSON.stringify(Object.entries(l)), JSON.stringify(Object.values(l)));
  r.push(JSON.stringify([...l]), Object.isFrozen([...l]), JSON.stringify(l.slice(1)), JSON.stringify(l.concat([1])), JSON.stringify([9, ...l, 8]), JSON.stringify(Array.from(l)), JSON.stringify({ ...l }));
  r.push(JSON.stringify(l.map((x) => x)), l.filter((x) => x).length, l.indexOf(l[1]), l.includes(l[2]), l.join('-').length, l.some((x) => x === null), l.reduce((s, x) => s + String(x).length, 0), JSON.stringify(l.at(-1)), JSON.stringify(l.find((x) => x)));
  const [a, , b, ...c] = l; r.push(JSON.stringify([a, b, c])); r.push(l[S], l[Symbol.iterator] === Array.prototype[Symbol.iterator], l.map === Array.prototype.map, 0 in l, '1' in l, 'length' in l, Object.hasOwn(l, 0), l.hasOwnProperty('length'), l.propertyIsEnumerable('length'));
  r.push(JSON.stringify(Object.getOwnPropertyDescriptor(l, 'length')), JSON.stringify(Object.getOwnPropertyDescriptor(l, 0)), Math.max(...l.map((x) => typeof x === 'number' ? x : 0)), String(l).length, JSON.stringify(l.toReversed?.() ?? null), l.lastIndexOf(l[0]));
  return r.map((x) => typeof x === 'string' ? x : JSON.stringify(x) ?? String(x)).join('|');
};
const change = (l) => [tries(() => { l[0] = 5; return 'set'; }), tries(() => { l[l.length] = 5; return 'added'; }), tries(() => { l['1'] = 5; return 'set'; }), tries(() => l.push(1)), tries(() => l.pop()), tries(() => l.shift()), tries(() => l.unshift(1)), tries(() => l.sort().length), tries(() => l.reverse().length), tries(() => l.splice(0, 1).length), tries(() => l.fill(0).length), tries(() => { l.length = 0; return 'cut'; }), tries(() => { l.length = l.length; return 'same'; }), tries(() => { l.name = 1; return 'added'; }), tries(() => { l[S] = 1; return 'added'; }), tries(() => delete l[0]), tries(() => delete l[77]), tries(() => { Object.defineProperty(l, 0, { value: 9 }); return 'defined'; }), tries(() => { Object.setPrototypeOf(l, null); return 'proto'; }), tries(() => Reflect.set(l, 0, 1)), tries(() => Reflect.deleteProperty(l, '0')), tries(() => Object.freeze(l) === l), tries(() => { l[0]++; return 'more'; }), tries(() => l.copyWithin(0, 1).length)].join();
for (const k of Object.keys(make)) for (const n of [0, 1, 3, 7, 20]) {
  const l = make[k](n), was = look(l), f = Object.freeze(l); if (f !== l) say('another one');
  const now = look(l); say(k, n, was); say(k, n, now); say(k, n, change(l)); if (look(l) !== now) say('CHANGED', now, look(l));
}
// The same places in the program with frozen ones and others.
const all = []; for (let i = 0; i < 300; i++) { const l = make[Object.keys(make)[i % 7]](5 + i % 4); all.push(i % 3 ? Object.freeze(l) : l); }
let sum = 0, texts = 0, lens = 0; for (let turn = 0; turn < 30; turn++) for (let i = 0; i < all.length; i++) {
  const l = all[i]; lens += l.length; const x = l[turn % 9], y = l[String(turn % 5)]; if (typeof x === 'number') sum += x; if (typeof y === 'string') texts += y.length; if (Array.isArray(l) && Object.isFrozen(l)) sum += 1;
  for (let j = 0; j < l.length; j++) if (l[j] === null) texts++;
}
say(sum, texts, lens);
let failed = 0; for (const l of all) { try { l[0] = l[1]; } catch { failed++; } try { l.push(l[0]); } catch { failed++; } try { l.length -= 1; } catch { failed++; } } say(failed, JSON.stringify(all.slice(0, 21)));
// A state that never changes, as programs do it.
let items = []; for (let i = 0; i < 100; i++) items.push(Object.freeze({ id: i, score: i % 10, meta: Object.freeze({ rev: 1 }) })); Object.freeze(items); const first = items;
for (let step = 0; step < 200; step++) { const next = [...items], i = step * 7 % next.length; next[i] = Object.freeze({ ...next[i], score: next[i].score + 1, meta: Object.freeze({ rev: next[i].meta.rev + 1 }) }); if (step % 50 === 49) next.push(Object.freeze({ id: 1000 + step, score: 0, meta: Object.freeze({ rev: 0 }) })); if (step % 60 === 59) next.splice(3, 1); items = Object.freeze(next); }
say(items.length, items.reduce((s, x) => s + x.score * 3 + x.meta.rev, 0), first.length, first.reduce((s, x) => s + x.score, 0), items.at(-1), Object.isFrozen(items), Object.isFrozen(items[4]), items.map((x) => x.id).join());
let nums = Object.freeze([1, 2, 3]); for (let i = 0; i < 60; i++) nums = Object.freeze([...nums, i * 0.5].slice(-9)); say(nums, nums.length, Math.min(...nums), nums.toString());
// Two names for one array, arrays in arrays, and one that is frozen while something goes over it.
const twice = make.ints(6), holder = { twice, list: [twice, twice] }; Object.freeze(twice); say(tries(() => { holder.list[1][2] = 1; return 'set'; }), holder.twice[2], twice === holder.list[0], holder.list.indexOf(twice));
const going = make.objects(5); let seen = ''; for (const x of going) { seen += x.id; if (x.id === 2) Object.freeze(going); else if (x.id < 2) going.push({ id: 10 + x.id, name: 'late' }); } say(seen, going.length, Object.isFrozen(going));
const by = make.ints(5); let n = 0; by.forEach((x, i) => { n += x; if (i === 1) Object.freeze(by); }); say(n, tries(() => by.push(1)));
const p = new Proxy(Object.freeze(make.texts(3)), { get: (t, k, r) => k === 'first' ? t[0] : Reflect.get(t, k, r) }); say(p.first, p[1], p.length, Array.isArray(p), Object.isFrozen(p), [...p], JSON.stringify(p), tries(() => { p[0] = 1; return 'set'; }));
const liar = new Proxy(Object.freeze(make.ints(3)), { get: (t, k) => k === '1' ? 7 : t[k] }); say(liar[0], tries(() => liar[1]), liar.length);
say(structuredClone(Object.freeze(make.objects(3))), Object.isFrozen(structuredClone(Object.freeze(make.ints(3)))), new Set(Object.freeze(make.ints(4))).size, new Map(Object.freeze(make.lists(3))).get(2), Object.fromEntries(Object.freeze(make.lists(2))));
class List extends Array { sum() { return this.reduce((a, b) => a + b, 0); } } const own = List.from([1, 2, 3]); Object.freeze(own); say(own.sum(), own instanceof List, own.length, tries(() => own.push(1)), own.map((x) => x * 2) instanceof List);
const named = make.ints(3); named.extra = 'e'; Object.freeze(named); say(named.extra, Object.keys(named), tries(() => { named.extra = 1; return 'set'; }), named.length);
const sealed = Object.seal(make.ints(3)); sealed[1] = 50; say(sealed, tries(() => sealed.push(1)), Object.isFrozen(sealed)); Object.freeze(sealed); say(Object.isFrozen(sealed), tries(() => { sealed[1] = 1; return 'set'; }), sealed);
const fn = (...a) => a.length + ':' + a.join(); say(fn(...Object.freeze(make.texts(4))), fn.apply(null, Object.freeze(make.ints(3))), String.fromCharCode(...Object.freeze([72, 105])), Object.freeze(['b', 'a']).toSorted?.() ?? ['a', 'b'], Object.freeze([[1], [2, 3]]).flat());
console.log(out.join('\n'));
