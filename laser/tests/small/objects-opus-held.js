// Whatever is needed after something of the program has run, with nothing else that leads to it. With a collection at every chance each line goes wrong if it isn't held.
'use strict';
const T = f => { try { return f(); } catch (e) { return e.name + ': ' + e.message; } };
let junk; const trash = () => { junk = []; for (let i = 0; i < 40; i++) junk.push('t' + i, { i }, [i], 'name' + i); return junk.length; };
let n = 0; const name = s => ('a longer text ' + s + ' and what follows ' + n++).slice(9);     // a piece of another text, of which a property gets a copy that nobody else knows
// a trap that says no, and then the name is told
console.log(T(() => { new Proxy({}, { set() { trash(); return false; } })[name('refused')] = {}; }));
console.log(T(() => { delete new Proxy({}, { deleteProperty() { trash(); return false; } })[name('kept')]; }));
console.log(T(() => { Object.defineProperty(new Proxy({}, { defineProperty() { trash(); return false; } }), name('defined'), { value: {} }); }));
// the receiver's own property is asked for by a trap, and then the value goes there under that name
{ const got = {}; const r = new Proxy(got, { getOwnPropertyDescriptor(t, k) { trash(); return Reflect.getOwnPropertyDescriptor(t, k); }, defineProperty(t, k, d) { trash(); return Reflect.defineProperty(t, k, d); } });
  Reflect.set({}, name('through'), { v: [1] }, r); r[name('direct')] = [2, [3]]; r.direct2 = 1; r.direct2 = { twice: 1 }; console.log(JSON.stringify(got)); }
// a setter whose value nobody else has, and a getter on an object that nobody else has
{ let kept; const o = { set [Symbol.iterator](v) { trash(); kept = v; } }; o[Symbol.iterator] = { a: ['held'] }; console.log(kept.a[0]); class S { set v(x) { trash(); trash(); this.w = x; } } const s = new S(); s.v = [name('value')]; console.log(s.w[0]); }
console.log(({ get a() { trash(); return this.b[0]; }, b: [name('this')] }).a, Reflect.get({ get a() { trash(); return this[0].x; } }, 'a', [{ x: name('receiver') }]));
// an element whose value becomes a number while it runs, on a list that nobody else has
{ const t = () => { const b = new ArrayBuffer(8); return [new Uint8Array(b), b]; }; const [x, b] = t(); x[1] = { valueOf() { trash(); return 7; } }; console.log(new Uint8Array(b).join()); new Float64Array(b)[0] = { [Symbol.toPrimitive]() { trash(); return 1.5; } }; console.log(new Float64Array(b)[0]); new BigInt64Array(b)[0] = { valueOf() { trash(); return BigInt('123456789012345678'); } }; console.log(new BigInt64Array(b)[0]); }
console.log(Reflect.defineProperty(new Uint8Array(2), 1, { value: { valueOf() { trash(); return 3; } } }));
{ let l = [1, 2, 3]; const w = l; l.length = { n: 0, valueOf() { l = null; trash(); return 1 + 0 * this.n++; } }; console.log(w.join(), w.length); T(() => { [1, 2, 3].length = { valueOf() { trash(); return 1; } }; }); console.log(T(() => { [name('x')].length = { valueOf() { trash(); return -1; } }; })); }
// the text of an error, which can run a method of the program
{ const was = Error.prepareStackTrace; const mk = () => { const e = new Error(name('message')); e.extra = { deep: [name('extra')] }; return e; }; const e = mk(); trash(); console.log(e.message, e.extra.deep[0], typeof e.stack, Object.getOwnPropertyDescriptor(mk(), 'stack') !== undefined, Object.keys(Object.freeze(mk())).join()); const d = mk(); Object.defineProperty(d, 'stack', { enumerable: true }); console.log(Object.keys(d).join(), typeof d.stack); d.stack = { new: name('stack') }; trash(); console.log(d.stack.new); Error.prepareStackTrace = was; }
// keys of a proxy, one after the other, while each trap runs
{ const seen = []; const mk = () => new Proxy({ [name('a')]: 1, [name('b')]: 2, [name('c')]: [3] }, { ownKeys(t) { trash(); return Reflect.ownKeys(t); }, getOwnPropertyDescriptor(t, k) { trash(); seen.push(k); return Reflect.getOwnPropertyDescriptor(t, k); }, defineProperty(t, k, d) { trash(); return Reflect.defineProperty(t, k, d); }, isExtensible(t) { trash(); return Reflect.isExtensible(t); }, preventExtensions(t) { trash(); return Reflect.preventExtensions(t); } });
  const f = Object.freeze(mk()); console.log(Object.isFrozen(f), Object.isSealed(f), JSON.stringify(f), Object.isFrozen(mk()), Object.isSealed(Object.seal(mk())), Object.keys(mk()).length, seen.length); }
// the last of its properties can still be changed, and only the list of names leads to that one
{ const mk = how => { const o = {}; for (let i = 0; i < 9; i++) Object.defineProperty(o, name('p' + i), { value: i, writable: i === 8 && how, configurable: i === 8 && !how }); return new Proxy(Object.preventExtensions(o), { ownKeys(t) { const l = Reflect.ownKeys(t); trash(); return l; }, getOwnPropertyDescriptor(t, k) { trash(); return Reflect.getOwnPropertyDescriptor(t, k); } }); };
  console.log(Object.isFrozen(mk(true)), Object.isSealed(mk(true)), Object.isFrozen(mk(false)), Object.isSealed(mk(false))); }
// names made for one call only, and the receiver's trap runs before they are needed
{ const seen = []; const r = new Proxy({}, { getOwnPropertyDescriptor(t, k) { trash(); trash(); return undefined; }, defineProperty(t, k, d) { seen.push(k); return true; } }); for (let i = 0; i < 6; i++) Reflect.set({}, name('to' + i), i, r); console.log(seen.join()); }
{ const p = new Proxy({}, { set(t, k) { trash(); trash(); return false; } }); for (let i = 0; i < 6; i++) console.log(T(() => { p[name('no' + i)] = i; }), T(() => { p[name('never')] += 'x'; })); }
// a prototype that only the call knows
{ const o = Object.setPrototypeOf({ a: 1 }, { [name('up')]: [name('there')] }); trash(); console.log(JSON.stringify(Object.getPrototypeOf(o))); const f = () => 1; f.prototype = { z: [name('proto')] }; trash(); console.log(f.prototype.z[0]); function g() {} const q = g.prototype; q.mark = [name('mark')]; trash(); console.log(g.prototype.mark[0], new g().mark[0], g.prototype.constructor === g); }
{ const it = [1, 2][Symbol.iterator](); it[name('own')] = [name('hung')]; trash(); console.log(JSON.stringify(it), Object.keys(it).length, it.next().value); it.next = null; trash(); console.log(Object.keys(it).length); }
