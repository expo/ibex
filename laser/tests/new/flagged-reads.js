// Properties that are hidden, read-only or fixed, read over and over at one place, next to getters, inherited and deleted ones.
function read(o) { return o.x }
function many(o, n) { let s = ''; for (let i = 0; i < n; i++) s += read(o) + ','; return s }
const flags = [];
for (let i = 0; i < 8; i++) flags.push({ writable: !!(i & 1), enumerable: !!(i & 2), configurable: !!(i & 4) });
for (const f of flags) {
  const o = { a: 1 };
  Object.defineProperty(o, 'x', { value: 'v' + JSON.stringify(f), ...f });
  console.log(many(o, 3));
  if (f.writable) { o.x = 'new'; console.log(many(o, 2)) }
  else { try { (function () { 'use strict'; o.x = 'no' })() } catch (e) { console.log(e.name) } console.log(read(o)) }
  if (f.configurable) { delete o.x; console.log(many(o, 2)) }
}
let calls = 0;
const g = { a: 1 };
Object.defineProperty(g, 'x', { get() { return ++calls }, enumerable: false, configurable: true });
console.log(many(g, 4), calls);
Object.defineProperty(g, 'x', { value: 'plain', writable: false, enumerable: false, configurable: true });
console.log(many(g, 2), calls);
Object.defineProperty(g, 'x', { get() { throw new Error('thrown') }, configurable: true });
try { many(g, 1) } catch (e) { console.log(e.message) }
// The same place sees the value from above, then an own one, then the one above again.
const up = {}; Object.defineProperty(up, 'x', { value: 'up', writable: false, configurable: true });
const low = Object.create(up); low.a = 1;
console.log(many(low, 3));
Object.defineProperty(low, 'x', { value: 'low', configurable: true });
console.log(many(low, 3));
delete low.x;
console.log(many(low, 3));
Object.defineProperty(up, 'x', { value: 'up again', configurable: true });
console.log(many(low, 2));
// Another name at the same position.
const p = { a: 1 }, q = { a: 1 };
Object.defineProperty(p, 'x', { value: 'px' }); Object.defineProperty(q, 'y', { value: 'qy' });
console.log(many(p, 2), many(q, 2), many(p, 2));
// Built-in ones, all hidden.
function keep(f) { return typeof f.prototype + f.prototype.constructor.name }
for (let i = 0; i < 3; i++) console.log(keep(Array), keep(Map), keep(Object));
const slice = () => Array.prototype.slice, was = slice();
console.log(slice() === was, slice() === was);
Array.prototype.slice = function () { return 'mine' };
console.log(slice() === was, [1, 2].slice(1));
Array.prototype.slice = was;
console.log(slice() === was, [1, 2].slice(1).join());
Object.freeze(p); console.log(many(p, 2), p.a);
