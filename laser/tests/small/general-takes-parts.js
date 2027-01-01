'use strict';
// What general code does in a quick way by now: taking things apart, lists made of several parts, names that are only known when it runs, views of bytes, and short lists that grow.
// The functions are called by a name that nobody knows, with things that nobody knows.
const g = globalThis, out = [];
const call = (name, ...a) => { let r; try { r = g['t_' + name](...a) } catch (e) { r = e.name + (e.name === 'RangeError' ? ': ' + e.message : '') } out.push(name + ' ' + (typeof r === 'string' ? r : JSON.stringify(r, (k, v) => v === undefined ? 'undefined' : Object.is(v, -0) ? '-0' : v !== v ? 'NaN' : v))) };
g.t_two = m => { const [a, b] = m; return [a, b] };
g.t_first = m => { const [a = 5] = m; return a };
g.t_rest = m => { const [a, ...b] = m; return [a, b] };
g.t_skip = m => { const [, , c] = m; return c };
g.t_loop = m => { const r = []; for (const [a, b] of m) r.push(a, b); return r };
g.t_named = (k, v) => ({ [k]: v });
g.t_twice = (k, v) => ({ a: 1, [k]: v, b: 2, [k + 'x']: 3 });
g.t_over = (k, v, o) => ({ ...o, [k]: v, a: 0 });
g.t_parts = (a, b) => [...a, 3, ...b];
g.t_only = a => [...a];
g.t_last = a => [0, ...a];
const gen = function* () { yield 1; yield 2; yield 3 };
const closes = () => ({ n: 0, [Symbol.iterator]() { return this }, next() { return { value: this.n++, done: false } }, return() { out.push('closed at ' + this.n); return {} } });
const held = Object.freeze([1, 2, 3]), long = [1, 2, 3, 4, 5, 6, 7, 8, 9], holes = [1, , 3], own = [1, 2]; own[Symbol.iterator] = function* () { yield 'own' };
const things = { list: [1, 2], empty: [], long, holes, held, own, text: 'a\u{1F600}b', set: new Set([1, 'b']), map: new Map([[1, 2], ['a', 'b']]), typed: new Uint8Array([7, 8, 9]), none: undefined, null: null, number: 5, object: { a: 1 } };
for (const k in things) for (const f of ['two', 'first', 'rest', 'skip', 'only', 'last']) { out.push(k); call(f, things[k]) }
for (const f of ['two', 'first', 'rest', 'only']) call(f, gen());
for (const f of ['two', 'first', 'skip']) call(f, closes());
for (const a of [[1, 2], new Set([8]), 'xy', new Map([[1, 2]]).keys(), gen(), held, holes, own, null, 5]) for (const b of [[1, 2], new Set([9]), new Map([[3, 4]]).entries(), undefined]) call('parts', a, b);
const it = [1, 2, 3, 4][Symbol.iterator](); it.next(); call('two', it); call('only', it);
const mi = new Map([[1, 2], [3, 4], [5, 6]]).values(); mi.next(); call('parts', mi, mi);
call('loop', new Map([[1, 2], [3, 4]])); call('loop', [[1, 2], 'xy', new Set([5, 6])]); call('loop', Object.entries({ a: 1, b: 2 }));
for (const k of ['a', 'b', '7', '-1', 'longer name', '', '__proto__', 7, 1.5, -0, null, undefined, true, 10n, { toString() { out.push('asked'); return 'made' } }]) { call('named', k, 1); call('twice', k, 1); call('over', k, 1, { z: 1, a: 9, 3: 4 }) }
const s = Symbol('s'); out.push(Object.getOwnPropertySymbols(g.t_named(s, 1)).length, Object.getOwnPropertyNames(g.t_named('__proto__', null)).join(), Object.getPrototypeOf(g.t_named('__proto__', null)) === Object.prototype);

// views of bytes
g.t_get = (v, n, at, le) => v['get' + n](at, le); g.t_set = (v, n, at, x, le) => v['set' + n](at, x, le);
g.t_i16 = (v, at) => v.getInt16(at); g.t_i16le = (v, at, le) => v.getInt16(at, le); g.t_f64 = (v, at, x) => { v.setFloat64(at, x); return v.getFloat64(at) }; g.t_u8 = (v, at, x) => { v.setUint8(at, x); return v.getUint8(at) };
g.t_f32 = (v, at, x) => { v.setFloat32(at, x, true); return v.getFloat32(at, true) }; g.t_i32 = (v, at, x) => { v.setInt32(at, x); return [v.getInt32(at), v.getUint32(at), v.getInt32(at, true), v.getUint8(at + 3)] };
g.t_sizes = v => [v.byteLength, v.byteOffset, v.buffer && v.buffer.byteLength, v.length];
const view = new DataView(new ArrayBuffer(24), 4, 16);
for (const n of ['Int8', 'Uint8', 'Int16', 'Uint16', 'Int32', 'Uint32', 'Float32', 'Float64']) for (const x of [1, -2, 300.7, -0, NaN, Infinity, '12', null, undefined, 2 ** 31, -(2 ** 33) - 1]) for (const le of [undefined, true, false, 1, '']) { call('set', view, n, 3, x, le); call('get', view, n, 3, le) }
for (const at of [0, 15, 16, -1, 1.9, NaN, '2', undefined, 2 ** 32]) { call('i16', view, at); call('i16le', view, at, true); call('f64', view, at, 1.5); call('u8', view, at, 513); call('f32', view, at, 0.1); call('i32', view, at, -5) }
call('i16', new Uint8Array(4), 0); call('i16', {}, 0); call('i16', { getInt16: x => x + 1 }, 1);
for (const v of [view, new ArrayBuffer(5), new Uint16Array(3), new Float64Array(0), [1], 'abc', { byteLength: 3 }, new DataView(new ArrayBuffer(0))]) call('sizes', v);
const nan = new DataView(new ArrayBuffer(8)); nan.setUint32(0, 0xfffc0000); nan.setUint32(4, 0x12345678); call('get', nan, 'Float64', 0); call('get', nan, 'Float32', 0);

// elements
g.t_at = (a, i) => a[i]; g.t_near = a => { const r = []; for (let i = -1; i < a.length + 1; i++) r.push(a[i]); return r }; g.t_code = (a, i) => a.charCodeAt(i); g.t_floor = (a, b) => [Math.floor(a), Math.max(a, b), Math.min(a, b, 3), Math.abs(a), Math.imul(a, b), Math.round(a), Math.sqrt(a)];
for (const a of [[1, 2], [1.5, -0, NaN], holes, held, 'héa\u{1F600}', new Int8Array([-1, 2]), new Uint8Array([255, 2]), new Uint8ClampedArray([300]), new Float32Array([0.1]), new Float64Array([0.1, NaN]), new Uint32Array([-1]), new Int16Array([-3]), new BigInt64Array(1).length, new Array(3), { 0: 'z', length: 1 }]) { call('near', a); for (const i of [0, 1, '1', 1.5, -1, 'length']) call('at', a, i) }
for (const i of [0, 1, 4, 9, -1, 1.7, NaN, undefined, '1', null]) { call('code', 'héa\u{1F600}', i); call('code', 'abc', i) }
call('code', [1], 0); call('code', { charCodeAt: () => 'mine' }, 0);
for (const a of [1.5, -1.5, -0, NaN, '7.9', null, undefined, {}, { valueOf() { out.push('value'); return 2.5 } }]) call('floor', a, 2);
g.t_grow = a => { const r = []; a.push(3); a.push(4); r.push(a.length, a[2], a[a.length - 1]); r.push(a.pop(), a.pop(), a.pop()); a.push('x', {}); a[a.length] = 5; r.push(a.length, a[0], a[1]); a.length = 0; r.push(a.pop(), a.length); a.push(9); r.push(a[0], a.at(-1), a.indexOf(9)); return r };
for (const a of [[1, 2], [], ['a', 'b'], [[], null], [1.5, 2.5], new Array(2), Array.from({ length: 2 }, (_, i) => i), 'ab'.split(''), held, { push() { }, length: 1 }]) call('grow', a);

// and once things are not as they usually are
Array.prototype[7] = 'from above'; for (const f of ['two', 'only', 'last', 'near']) { call(f, [1, 2]); call(f, [, 1]); } call('parts', [1], [2]); delete Array.prototype[7];
const was = Array.prototype[Symbol.iterator]; Array.prototype[Symbol.iterator] = function () { out.push('over a list'); return was.call(this) }; for (const f of ['two', 'first', 'rest', 'only']) call(f, [1, 2]); call('parts', [1], new Set([2])); Array.prototype[Symbol.iterator] = was;
const code = String.prototype.charCodeAt; String.prototype.charCodeAt = function (i) { return -code.call(this, i) }; call('code', 'abc', 1); String.prototype.charCodeAt = code; call('code', 'abc', 1);
Object.defineProperty(DataView.prototype, 'byteLength', { get() { return 'mine' }, configurable: true }); call('sizes', view);
console.log(out.join('\n'));
