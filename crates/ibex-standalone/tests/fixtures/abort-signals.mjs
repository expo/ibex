// Signal state behind proxies, handler replacement, composites and one-shot aborts.
import assert from 'node:assert';

const log = [], controller = new AbortController(), { signal } = controller;
const proxy = new Proxy(new Proxy(signal, { get: Reflect.get }), {});
assert.deepStrictEqual([proxy.aborted, proxy.reason, signal.onabort], [false, undefined, null]);
signal.addEventListener('abort', () => log.push('first'));
signal.onabort = () => log.push('replaced');
const handler = function (event) { log.push([this === signal, event.type, event.isTrusted]); };
signal.onabort = handler;
assert.strictEqual(signal.onabort, handler);
signal.addEventListener('abort', () => log.push('second'));
const any = AbortSignal.any([signal, new AbortController().signal]), nested = AbortSignal.any([any]);
any.addEventListener('abort', () => log.push('any'));
nested.onabort = () => log.push('nested');
const target = new EventTarget();
target.addEventListener('x', () => log.push('not removed'), { signal });
const removed = new AbortController().signal;
removed.onabort = handler;
removed.onabort = 3;
assert.strictEqual(removed.onabort, null);

controller.abort('why');
controller.abort('again');
target.dispatchEvent(new Event('x'));
assert.deepStrictEqual(log, ['first', [true, 'abort', true], 'second', 'any', 'nested']);
assert.deepStrictEqual([proxy.aborted, proxy.reason, signal.reason, any.reason, nested.reason], [true, 'why', 'why', 'why', 'why']);

const revoked = Proxy.revocable(signal, {});
revoked.revoke();
for (const bad of [revoked.proxy, {}, new Proxy({}, {}), AbortSignal.prototype])
  assert.throws(() => Reflect.get(AbortSignal.prototype, 'aborted', bad), TypeError);
assert.deepStrictEqual(Object.keys(new AbortController().signal), []);

const aborted = AbortSignal.abort();
assert.deepStrictEqual([aborted.reason.name, AbortSignal.any([aborted]).aborted, AbortSignal.any([]).aborted], ['AbortError', true, false]);
// Unobserved composites are pruned. An observed one still fires, once.
const source = new AbortController();
for (let i = 0; i < 100; i++) AbortSignal.any([source.signal]);
let fired = 0;
AbortSignal.any([source.signal]).addEventListener('abort', () => fired++);
source.abort();
assert.strictEqual(fired, 1);
const keep = setTimeout(() => {}, 10000);
const timeout = AbortSignal.timeout(2);
await new Promise(resolve => { timeout.onabort = resolve; });
assert.strictEqual(timeout.reason.name, 'TimeoutError');
clearTimeout(keep);
console.log('ok');
