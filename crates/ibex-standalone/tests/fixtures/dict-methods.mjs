// Method calls on dictionary-shaped objects, weak sets and setters of other modules stay correct after a site warms up.
// @ref LLP 0019.003#3-built-in-identity-and-discovery — the interpreter answers these without a general lookup
import assert from 'node:assert';
import { Readable } from 'node:stream';
import { IncomingMessage } from 'node:http';
import constructs from './module-constructs.cjs';

const { Guarded } = constructs;
const make = m => { const o = {}; for (let i = 0; i < 300; i++) o['k' + i] = i; o.m = m; return o; };
const site = o => o.m();
const [a, b] = [make(() => 'a'), make(() => 'b')], big = make(function () { return this === big; });
const inherits = Object.setPrototypeOf(make(() => 'own'), { m: () => 'proto' });
for (let i = 0; i < 40; i++) assert.deepStrictEqual([a, b, big, inherits, { m: () => 's' }].map(site), ['a', 'b', true, 'own', 's']);
a.m = () => 'a2';
delete inherits.m;
Object.defineProperty(b, 'm', { get() { return () => this.k3; } });
for (let i = 0; i < 5; i++) assert.deepStrictEqual([a, inherits, b, big].map(site), ['a2', 'proto', 3, true]);
inherits.m = () => 'again';
delete a.m;
assert.strictEqual(site(inherits), 'again');
assert.throws(() => site(a), TypeError);

const keys = Array.from({ length: 300 }, (_, i) => ({ i }));
const weak = new WeakSet(keys.slice(0, 5));
const has = (set, key) => set.has(key);
for (let i = 0; i < 300; i++) {
  assert.strictEqual(has(weak, keys[i]), i < 5);
  weak.add(keys[i]);
  assert.strictEqual(has(weak, keys[i]), true);
  if (i % 3 === 0) { weak.delete(keys[i]); assert.strictEqual(has(weak, keys[i]), false); }
}
class Marks extends WeakSet { has(key) { return super.has(key) ? 'yes' : 'no'; } }
const marks = new Marks([keys[1]]);
for (let i = 0; i < 10; i++) {
  assert.deepStrictEqual([has(marks, keys[1]), has(weak, keys[1]), has(new Set([keys[1]]), keys[1]), has(new WeakMap([[keys[1], 0]]), keys[1])], ['yes', true, true, true]);
  assert.deepStrictEqual([has(marks, 1), has(weak, 1), has(weak, 'x'), weak.has()], ['no', false, false, false]);
}
assert.throws(() => has({ has: WeakSet.prototype.has }, keys[1]), TypeError);
assert.throws(() => WeakSet.prototype.has.call(new Set(), keys[1]), TypeError);

const stream = new Readable({ read() {} }), message = new IncomingMessage(null);
const set = (o, v) => o.destroyed = v;
for (let i = 0; i < 20; i++) for (const o of [stream, message, {}]) {
  assert.strictEqual(set(o, true), true);
  assert.strictEqual(o.destroyed, true);
  assert.strictEqual(set(o, false), false);
  assert.strictEqual(o.destroyed, false);
}
// A setter's result is ignored, it can assign again, and its error unwinds into the caller.
const guarded = new Guarded();
const assign = v => { try { return guarded.v = v; } catch (e) { return e.message; } };
for (let i = 0; i < 40; i++) {
  assert.deepStrictEqual([assign(i), guarded.v, assign(-1), guarded.v, assign(350), guarded.v], [i, i, 'negative', i, 350, 50]);
}
console.log('ok');
