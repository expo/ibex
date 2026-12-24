// `new` and `super()` on classes that live in another module: built-ins, and built-ins calling back.
// @ref LLP 0019.003#3-built-in-identity-and-discovery — the instance, new.target and errors are the caller's
import assert from 'node:assert';
import { EventEmitter } from 'node:events';
import { Readable, Transform, PassThrough } from 'node:stream';
import { createRequire } from 'node:module';
import { AsyncResource } from 'node:async_hooks';
import vm from 'node:vm';

const N = 300;
// Plain construction: identity, prototype and own state are separate for each instance.
let last;
for (let i = 0; i < N; i++) {
  const e = new EventEmitter(), t = new EventTarget(), ev = new Event('x' + i, { cancelable: i % 2 === 0 });
  assert(e instanceof EventEmitter && t instanceof EventTarget && ev instanceof Event);
  assert.strictEqual(Object.getPrototypeOf(e), EventEmitter.prototype);
  assert.deepStrictEqual([ev.type, ev.cancelable, e.listenerCount('a')], ['x' + i, i % 2 === 0, 0]);
  e.on('a', () => {});
  assert(e !== last); last = e;
}
// Subclasses, explicit and implicit constructors, arguments and fields.
class A extends EventEmitter { n = 7; constructor(v) { super({ captureRejections: v }); this.v = v; this.nt = new.target; } }
class B extends A { constructor(v) { super(v); this.b = [v]; } }
class C extends EventEmitter {}
class D extends EventTarget { constructor() { super(); this.d = 1; } }
class E extends Event { constructor(t) { super(t, { bubbles: true }); } get twice() { return this.type + this.type; } }
class F extends Transform { constructor() { super({ highWaterMark: 3 }); } _transform(c, _, d) { d(null, c); } }
class R extends AsyncResource { constructor() { super('R'); } }
for (let i = 0; i < N; i++) {
  const b = new B(i % 2 === 1), c = new C(), d = new D(), e = new E('q');
  assert.deepStrictEqual([b.n, b.v, b.b[0], b.nt === B, b.constructor === B], [7, i % 2 === 1, i % 2 === 1, true, true]);
  assert(b instanceof EventEmitter && c instanceof C && d instanceof EventTarget && d.d === 1);
  assert.deepStrictEqual([e.twice, e.bubbles, e instanceof E], ['qq', true, true]);
  let hits = 0; d.addEventListener('q', () => hits++); d.dispatchEvent(e); assert.strictEqual(hits, 1);
  if (i < 30) assert(new F().readableHighWaterMark === 3 && new R().asyncId() > 0);
}
// Throws leave through the caller's handler with the caller still usable.
let caught = 0;
for (let i = 0; i < N; i++) {
  try { new Event(); } catch (e) { assert(e instanceof TypeError); caught++; }
  try { new (class extends Event { constructor() { super(); } })(); } catch (e) { assert(e instanceof TypeError); caught++; }
  try { new URL('nope'); } catch (e) { assert(e instanceof TypeError); caught++; }
  assert.deepStrictEqual({ a: [i, 'x'] }, { a: [i, 'x'] });
}
assert.strictEqual(caught, 3 * N);
assert.throws(() => EventTarget(), TypeError);
assert.throws(() => new (EventEmitter.prototype.on.bind(1))(), TypeError);
// User functions as constructors, called from a built-in or another module.
const other = createRequire(import.meta.url)('./module-constructs.cjs');
function Old(a, b) { this.sum = a + b; this.nt = new.target === Old; }
function Ret(o) { this.x = 1; return o; }
class Base { constructor(...a) { this.a = a; this.nt = new.target; } }
class NoSuper extends Base { constructor() { if (false) super(); } }
class RetObj extends Base { constructor(o) { super(); return o; } }
for (let i = 0; i < N; i++) {
  assert.deepStrictEqual({ ...other.make(Old, i, 2) }, { sum: i + 2, nt: true });
  assert.strictEqual(other.make(Ret, 5).x, 1);
  const o = {}; assert.strictEqual(other.make(Ret, o), o);
  assert.strictEqual(other.make(RetObj, o), o);
  const b = other.make(Base, 1, 2, 3); assert(b.nt === Base && b.a.length === 3);
  assert.throws(() => other.make(NoSuper), ReferenceError);
  assert.throws(() => other.make(RetObj, 5), TypeError);
  const s = other.sub(Base, i); assert(s.nt === s.constructor && s.a[0] === i && s.y === 2);
  assert.throws(() => other.make(() => {}), TypeError);
  assert.throws(() => other.make({ m() {} }.m), TypeError);
}
// A changed prototype applies to the next instance.
const first = other.make(Old, 1, 2), proto = { swapped: true }; Old.prototype = proto;
assert.strictEqual(Object.getPrototypeOf(other.make(Old, 1, 2)), proto);
assert.notStrictEqual(Object.getPrototypeOf(first), proto);
Old.prototype = 5; assert.strictEqual(Object.getPrototypeOf(other.make(Old, 1, 2)), Object.prototype);
// Collections inside the constructor move the instance and the arguments.
class Heavy { constructor(o) { this.o = o; const k = []; for (let i = 0; i < 300; i++) k.push({ i, s: 'y' + i }); this.k = k.length + o.v; } }
for (let i = 0; i < 40; i++) { const h = other.make(Heavy, { v: i }); assert.deepStrictEqual([h.k, h.o.v, h instanceof Heavy], [300 + i, i, true]); }
// Stacks name the constructor and endless recursion is a RangeError.
class Trace { constructor() { this.s = new Error('s').stack; } }
assert.match(other.make(Trace).s, /new Trace[^]*module-constructs.cjs/);
class Endless { constructor() { other.make(Endless); } }
assert.throws(() => other.make(Endless), RangeError);
assert.strictEqual(new (vm.runInThisContext('(class V { constructor(a) { this.a = a; } })'))(4).a, 4);
const p = new PassThrough(); let text = ''; p.on('data', c => { text += c; }); p.end('done');
await new Promise(r => p.on('end', r)); assert.strictEqual(text, 'done');
assert.strictEqual(Reflect.construct(EventEmitter, [], B) instanceof B, true);
assert(new Readable({ read() {} }).readable);
console.log('ok');
