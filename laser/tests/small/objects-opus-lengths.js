// The length of lists, and what is far away in them: also on lists of numbers that compiled code has a form for.
'use strict';
const T = f => { try { return f(); } catch (e) { return e.name + ': ' + e.message; } };
const show = l => [l.length, Object.keys(l).join(), Object.getOwnPropertyNames(l).join(), Object.keys(l).length].join(' | ');
{ const a = [1]; a[5000000] = 2; console.log(show(a), a[5000000], a[1], 1 in a, a.indexOf(2)); a.length = 3; console.log(show(a)); a.push(9); console.log(show(a), a[3]); }
{ const a = [1]; a.length = 5000001; console.log(show(a), a[1], a[5000000]); a[4999999] = 'x'; console.log(show(a)); a.length = 1; console.log(show(a), a[0]); }
{ const a = [1.5, 2.5]; a[3000000] = 0.5; console.log(show(a)); for (let i = 2; i < 40; i++) a[i] = i; console.log(show(a)); }
{ const a = ['x', 'y']; a[2000000] = 'z'; a[2000001] = 'w'; console.log(show(a), a.pop(), show(a)); }
{ const a = []; a[4294967294] = 1; console.log(a.length, Object.keys(a).join(), T(() => a.push(2)), a.length, a[4294967295], Object.keys(a).join()); a.length = 0; console.log(show(a)); }
{ const a = [1, 2, 3]; a[2000000] = 4; Object.defineProperty(a, 1500000, { get() { return 'far'; }, enumerable: true, configurable: true }); console.log(show(a), a[1500000]); a.length = 1500001; console.log(show(a)); a.length = 2; console.log(show(a)); }
const stay = (i, n) => { const l = []; for (let k = 0; k < n; k++) l.push(k * 2); Object.defineProperty(l, i, { configurable: false, value: 'stays' }); return l; };
for (const [i, n, to] of [[0, 1, 0], [0, 5, 0], [2, 5, 1], [4, 5, 0], [2, 5, 3], [2, 5, 4]]) {
  const l = stay(i, n); console.log(T(() => { l.length = to; return 'set'; }), show(l)); const k = stay(i, n); console.log(Reflect.set(k, 'length', to), show(k));
  const j = stay(i, n); console.log(Reflect.defineProperty(j, 'length', { value: to, writable: false }), show(j), Object.getOwnPropertyDescriptor(j, 'length').writable, T(() => { j[n] = 1; }));
}
{ const l = [1, , 3, , ,]; Object.seal(l); console.log(show(l), Reflect.set(l, 'length', 0), show(l), Object.isSealed(l)); }
{ const l = [1, 2, , ,]; Object.preventExtensions(l); console.log(T(() => l.push(5)), show(l), T(() => { l[2] = 1; }), T(() => { l.length = 3; return l.length; }), T(() => l.pop()), show(l)); }
{ const l = [1, 2]; l.extra = 1; Object.preventExtensions(l); console.log(T(() => l.push(5)), show(l), T(() => { l[2] = 1; return 'set'; }), T(() => { l[1] = 7; return l[1]; })); }
{ const l = Object.freeze([1, 2]); console.log(T(() => l.push(5)), T(() => { l.length = 0; }), T(() => { l.length = 2; }), T(() => l.pop()), Reflect.set(l, 'length', 2), Reflect.defineProperty(l, 'length', { value: 2 }), Reflect.defineProperty(l, 'length', { value: 1 }), show(l)); }
{ const l = Object.freeze([]); console.log(T(() => l.pop()), T(() => l.push(1)), T(() => { l.length = 0; }), Object.isFrozen(l), show(l)); }
{ const l = [1, 2, 3]; Object.defineProperty(l, 'length', { writable: false }); console.log(T(() => { l[3] = 1; }), T(() => l.push(1)), T(() => { l[1] = 'ok'; return l[1]; }), T(() => l.pop()), delete l[0], show(l), Reflect.defineProperty(l, 'length', { writable: true }), Reflect.defineProperty(l, 'length', { value: 3, writable: false })); }
{ const l = [1, 2, 3]; let n = 0; const twice = { valueOf() { n++; l.push(n); return 2; } }; l.length = twice; console.log(show(l), n); console.log(T(() => { l.length = -1; }), T(() => { l.length = 1.5; }), T(() => { l.length = '1'; return l.length; }), T(() => { l.length = 4294967296; }), T(() => { l.length = {}; }), T(() => { l.length = Symbol(); }), T(() => { l.length = 1n; })); }
{ const l = [3, 1, 2]; Object.defineProperty(l, 1, { get() { return 'g'; }, configurable: true, enumerable: false }); console.log(show(l), l.join(), JSON.stringify(l), T(() => { l[1] = 0; })); }
