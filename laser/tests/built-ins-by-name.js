// Built-in functions called by their usual names on values of any kind, on what is not what it seems, and changed ones.
const any = (x) => (globalThis.k ? x : x);
const calls = {
  push: (a, x) => a.push(x), at: (a, i) => a.at(i), get: (m, k) => m.get(k), has: (m, k) => m.has(k), set: (m, k, x) => m.set(k, x), add: (s, k) => s.add(k), exec: (r, s) => r.exec(s), view: (x) => ArrayBuffer.isView(x),
};
const show = (x) => x instanceof Map ? 'Map' + JSON.stringify([...x]) : x instanceof Set ? 'Set' + JSON.stringify([...x]) : x instanceof WeakMap ? 'WeakMap' : Object.is(x, -0) ? '-0' : typeof x === 'function' ? 'fn' : JSON.stringify(x);
const attempt = (n, ...l) => { try { return show(calls[n](...l)) } catch (e) { return e.constructor.name } };
class M extends Map { get(k) { return 'mine ' + super.get(k) } }
class N extends Map { own(k, x) { const g = this.get(k); if (g === undefined) this.set(k, [x]); else g.push(x); return this } }
class S extends Set { add(k) { return super.add(String(k)) } }
class A extends Array { push(x) { return super.push(x, x) } }
const wk = {}, wk2 = [], frozen = Object.freeze([1, 2]);
const make = () => {
  const holes = [1, , 3], named = [1, 2]; named.x = 1;
  return [[1, 2, 3], [], holes, named, frozen, new A(), 'text', { push(x) { return 'p' + x }, at(x) { return 'a' + x }, get(k) { return 'g' + k }, has(k) { return 'h' + k }, set(k, x) { return 's' + k + x }, add(k) { return 'd' + k }, exec(s) { return 'e' + s } },
    new Map([[1, 'one'], ['a', { v: 1 }], [NaN, 'nan'], [0, 'zero'], [wk, 'wk']]), new Set([1, 'a', NaN, 0, wk]), new M([[1, 2]]), new N([[1, 2]]), new S(['1']), new WeakMap([[wk, 5], [wk2, 6]]), new WeakSet([wk]),
    new Uint8Array([1, 2]), new DataView(new ArrayBuffer(4)), /a(b)?/g, /(?<y>\d+)-/, /x/y, null, undefined, 5, new Proxy([1, 2], {}), new Proxy(new Map(), {})];
};
const args = [1, 'a', NaN, -0, 0, -1, 1.5, wk, wk2, undefined, null, 'ab ab', '12-3', 'xx', true, Symbol.iterator, 7];
function all() {
  const out = [];
  for (const n of Object.keys(calls)) {
    const l = make();
    for (let i = 0; i < l.length; i++) { const r = []; for (const a of args) r.push(attempt(n, any(l[i]), any(a), any(r.length))); out.push(n + ' ' + i + ' ' + r.join(' ')); if (n === 'push' || n === 'set' || n === 'add') { try { out.push(show(l[i]).slice(0, 300)) } catch (e) { out.push(e.constructor.name) } } }
  }
  return out;
}
const one = all(); console.log(one.join('\n'));
// Often, so that it is the usual case, with results that are used in different ways.
const m = new Map(), s = new Set(), w = new WeakMap(), list = [], stack = [], g = new N(); let sum = 0;
for (let i = 0; i < 3000; i++) {
  const k = i % 3 ? 'k' + i % 50 : i % 50; m.set(k, i); if (s.has(k)) sum++; else s.add(k); sum += m.get(k) + (stack.push(i) & 3); if (i % 7 === 0) stack.pop(); sum += stack.at(-1) ?? 0; g.own(k, i);
  const o = { i }; list.push(o); w.set(o, i); sum += w.get(list.at(-1)) + (w.has(o) ? 1 : 0);
}
console.log(sum, m.size, s.size, stack.length, [...g].map(([k, v]) => k + ':' + v.length).join());
// Changed built-ins.
const old = { push: Array.prototype.push, at: Array.prototype.at, get: Map.prototype.get, has: Set.prototype.has, exec: RegExp.prototype.exec, view: ArrayBuffer.isView };
Array.prototype.at = function (i) { return ['changed', i, this.length] }; Map.prototype.get = function (k) { return 'changed ' + String(k) }; Set.prototype.has = () => 'maybe'; RegExp.prototype.exec = () => null; ArrayBuffer.isView = () => 'who knows';
const two = all().map((x, i) => x === one[i] ? '.' : x); console.log(two.join('\n'));
Array.prototype.at = old.at; Map.prototype.get = old.get; Set.prototype.has = old.has; RegExp.prototype.exec = old.exec; ArrayBuffer.isView = old.view;
// Something with a number for a name on the prototype of arrays.
let seen = '';
Object.defineProperty(Array.prototype, '2', { configurable: true, get() { return 'inherited' }, set(x) { seen += 'set ' + x + ' ' } });
const odd = [1, 2]; const a1 = calls.at(odd, 2), a2 = calls.push(odd, 9), a3 = odd.length, a4 = calls.at(odd, 2); delete Array.prototype[2];
console.log(seen, a1, a2, a3, a4);
console.log(all().join() === one.join());
