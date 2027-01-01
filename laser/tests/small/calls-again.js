// The same function again and again: `map`, `sort`, `replace` and the like. What is found out the first time has to hold for the others, whatever the callback does meanwhile.
const say = (...a) => console.log(...a);
const tried = f => { try { return f(); } catch (e) { return e.name + ': ' + e.message; } };
const list = n => Array.from({ length: n }, (_, i) => i);
// other kinds of arguments from some turn on
const kind = x => typeof x === 'number' ? x + 1 : typeof x === 'string' ? x + '1' : Array.isArray(x) ? x.length : x && x.a !== undefined ? x.a : 'none';
for (let round = 0; round < 60; round++) { const r = [1, 2, 'a', [1, 2], { a: 5 }, null, undefined, { a: 'b' }, 1.5, -0].map(kind); if (round === 59) say(r.join()); }
function Obj(a) { this.a = a; } const objs = list(200).map(i => new Obj(i)); let sum = 0;
objs.forEach(function (o, i, l) { sum += o.a + (this ? this.k : 0); if (i === 50) o.extra = 1; if (i === 100) l[150] = { a: 'text' }; if (i === 120) delete l[130].a; }, { k: 1 }); say(sum);
// `this` in sloppy and strict functions, arrows and bound ones
say([1].map(function () { return typeof this; }, 5).join(), [1].map(function () { 'use strict'; return typeof this; }, 5).join(), [1].map(function () { return this === globalThis; }).join(), [1].map(function () { 'use strict'; return this; }).join());
const me = { k: 3, f() { return [1, 2].map(x => x * this.k); } }; say(me.f().join(), [1, 2].map(function (x) { return x * this.k; }.bind({ k: 7 }), { k: 1 }).join());
// `arguments`, the rest, defaults, and more registers than arguments
say(JSON.stringify([5, 6].map(function () { return arguments.length + ':' + arguments[0] + ':' + arguments[1]; })), [5, 6].map((...r) => r.length + ':' + r[2].length).join(), [5, 6].map((a, b, c, d = b + 1, [e, f] = [a, d]) => a + b + d + e + f).join());
say('abcabc'.replace(/(a)(x)?(b)/g, function (m, a, x, b, at, all) { return [m, a, x, b, at, all, arguments.length].join('|') + ';'; }));
say('aXbXc'.replace('X', (m, at) => m + at), 'aXbX'.replaceAll('X', function (m, at) { return at; }), 'a1b2'.replace(/(?<d>\d)/g, (...r) => JSON.stringify(r[r.length - 1])));
// it throws in the middle, and goes on elsewhere
for (let i = 0; i < 3; i++) say(tried(() => list(10).map(x => { if (x === 7) throw new RangeError('at ' + x); return x; })), tried(() => list(10).sort((a, b) => { if (a === 3 || b === 3) throw new TypeError('three'); return a - b; })));
say(tried(() => [1].map(class Q { })), tried(() => [3, 1].sort(5)), tried(() => [1].map({})), tried(() => 'aa'.replace(/a/g, class W { })), tried(() => [1, 2].reduce(null)));
// the callback calls the same function, and itself
const depth = d => d === 0 ? 1 : [1, 2].map(() => depth(d - 1)).reduce((a, b) => a + b); say(depth(8));
const sorter = (a, b) => { [3, 1, 2].sort((x, y) => x - y); return b - a; }; say([1, 3, 2, 5, 4].sort(sorter).join());
// what is in the way of compiled code: a prototype changes in the middle of it
let calls = 0; const watch = x => { calls++; if (x === 40) Array.prototype.foo = 1; if (x === 60) delete Array.prototype.foo; if (x === 80) Object.prototype.bar = 5; return x + (({}).bar | 0); }; say(list(100).map(watch).slice(78, 84).join(), calls); delete Object.prototype.bar;
// different functions at the same place, of all kinds
const fs = [x => x + 1, function (x) { return x + 2; }, Math.sqrt, String, Number, Boolean, parseInt, ((a, b) => a + b).bind(null, 10), new Proxy(x => x * 3, {}), x => { return { x }; }, function* (x) { yield x; }, async x => x, Object, Symbol, BigInt, isNaN];
for (let i = 0; i < 40; i++) for (const f of fs) { const r = [4, 9].map(f); if (i === 39) say(r.map(y => typeof y === 'object' ? Object.prototype.toString.call(y) + JSON.stringify(y) : typeof y === 'symbol' ? y.toString() : typeof y + String(y)).join(' ')); }
// a closure is made anew each time, with other things in it
let out = []; for (let i = 0; i < 100; i++) { const k = i % 3 === 0 ? i : 't' + i; out = list(3).map(x => k + x); } say(out.join()); for (let i = 0; i < 100; i++) out = list(3).map(x => (i > 50 ? 'late' : i) + x); say(out.join());
// what it gives back holds nothing else in its way: many things, and long texts as pieces of others
const text = 'the quick brown fox jumps over the lazy dog '.repeat(20); say(text.replace(/\w+/g, w => w.length > 4 ? w.toUpperCase() : w + w).slice(0, 80), text.split(' ').map(w => ({ w: w + w, n: [w.length] })).filter(o => o.n[0] > 4).map(o => o.w).slice(0, 6).join());
let kept = []; const big = list(3000).map(i => { const o = { i, s: 'item number ' + i }; if (i % 100 === 0) kept = kept.concat([o]); return [o, o.s.slice(3)]; }); say(big.length, big[2999][0].s, big[7][1], kept.map(o => o.i).slice(-3).join());
// other things that call back: Array.from, Map, Set, typed arrays, JSON, getters, toString, valueOf
say(Array.from('héy', c => c.charCodeAt(0)).join(), Array.from({ length: 3 }, function (x, i) { return this.z + i; }, { z: 5 }).join()); const m = new Map([[1, 'a'], [2, 'b']]); let s = ''; m.forEach(function (v, k, all) { s += v + k + all.size + this.q; if (k === 2 && m.size < 5) m.set(m.size + 1, 'n'); }, { q: '.' }); say(s); s = ''; new Set([3, 4]).forEach((v, k, all) => { s += v + k + all.size; }); say(s);
say(new Uint8Array([3, 1, 2]).map(x => x * 100).sort((a, b) => b - a).join(), new Float64Array([1, 2, 3]).reduce((a, x, i, l) => a + x * l.length), JSON.stringify({ a: [1, { b: 2 }] }, function (k, v) { return typeof v === 'number' ? v + (Array.isArray(this) ? 100 : 0) : v; }), JSON.stringify(JSON.parse('{"a":[1,2,{"b":null}]}', function (k, v) { return v === null ? Object.keys(this).length : v; })));
say([1, 2, 3, 4, 5].findLast(x => x < 4), [1, 2, 3].flatMap(x => [x, x * 2]).join(), [5, 1, 10].toSorted().join(), [5, 1, 10].toSorted((a, b) => a - b).join(), JSON.stringify(Object.groupBy([1, 2, 3], x => x % 2 ? 'odd' : 'even')), [1, 2, 3].some(x => x > 2), [1, 2, 3].every(function (x) { return x < this.top; }, { top: 3 }));
