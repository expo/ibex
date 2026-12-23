// @ref LLP 0019.003#35-large-argument-lists — native code that runs in place of
// script keeps its limits: the stack runs out as a RangeError, a worker can still
// be stopped, and a collection still rejects what it can't hold.
import assert from 'node:assert/strict';
import { EventEmitter } from 'node:events';
import { isDeepStrictEqual } from 'node:util';
import { Worker, isMainThread, parentPort } from 'node:worker_threads';

// Each level refers to the one below twice, so comparing takes 2^60 steps.
const shared = () => { let o = {}; for (let i = 0; i < 60; i++) o = { a: o, b: o }; return o; };
if (!isMainThread) {
  const [a, b] = [shared(), shared()];
  parentPort.postMessage('ready');
  isDeepStrictEqual(a, b);
  parentPort.postMessage('done');
} else {
  const worker = new Worker(new URL(import.meta.url));
  assert.equal(await new Promise(resolve => worker.once('message', resolve)), 'ready');
  worker.once('message', () => assert.fail('compared 2^60 pairs'));
  assert.equal(await worker.terminate(), 1);

  const nest = n => { let o = 1; while (n--) o = [o]; return o; };
  const [x, y] = [nest(100), nest(100)];
  const emitter = new EventEmitter();
  const forms = {
    toJSON: step => JSON.stringify({ toJSON: step }),
    emit: step => { emitter.once('e', step); emitter.emit('e'); },
    flatMap: step => [0].values().flatMap(() => { step(); return []; }).next(),
    from: step => Array.from([0], step),
    getter: step => Object.assign({}, { get a() { step(); return 1; } }),
    species: step => Reflect.apply(Array.prototype.map, Object.assign([0], { constructor: { get [Symbol.species]() { step(); return undefined; } } }), [v => v]),
  };
  for (const [name, form] of Object.entries(forms)) {
    let depth = 0;
    const down = () => { depth++; assert(isDeepStrictEqual(x, y)); form(down); };
    assert.throws(down, { name: 'RangeError' }, name);
    assert(depth > 50, `${name} ${depth}`);
  }

  class Weak extends WeakSet { }
  Object.defineProperty(Weak.prototype, 'add', { value: Set.prototype.add });
  class WeakPairs extends WeakMap { }
  Object.defineProperty(WeakPairs.prototype, 'set', { value: Map.prototype.set });
  for (const f of [() => new Weak([1]), () => new Weak(new Set([{}])), () => new WeakPairs([[1, 2]]), () => new WeakPairs(new Map([[{}, 1]]))])
    assert.throws(f, TypeError);
  console.log('ok');
}
