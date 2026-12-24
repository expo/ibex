// queueMicrotask keeps its order, arguments and errors, whichever queue holds a job.
import assert from 'node:assert';
import { AsyncLocalStorage } from 'node:async_hooks';
import { once } from 'node:events';
import { Worker } from 'node:worker_threads';

const log = [], errors = [];
const say = value => () => { log.push(value); };
process.on('uncaughtException', (error, origin) => { errors.push([error?.message ?? error, origin]); log.push('caught'); });

function round() {
  queueMicrotask(function (...rest) { log.push([rest.length, arguments.length, this === undefined]); });
  Promise.resolve('then').then(value => log.push(value));
  queueMicrotask(() => {
    log.push('a');
    queueMicrotask(say('a1'));
    Promise.resolve().then(say('a2'));
    queueMicrotask(say('a3'));
  });
  (async () => { await 0; log.push('await'); await 0; log.push('await2'); })();
  queueMicrotask(async () => { log.push('async'); await 0; log.push('async2'); });
  queueMicrotask(log.push.bind(log, 'bound'));
  queueMicrotask(() => { queueMicrotask(say('after throw')); throw new Error('one'); });
  queueMicrotask(say('next'));
  queueMicrotask(() => { throw undefined; });
  queueMicrotask(class A {});
  // More jobs than the staging buffer holds.
  for (let i = 0; i < 200; i++) queueMicrotask(() => { if (i % 50 === 7) throw i; if (i % 50 === 8) log.push(i); });
}
const expected = [[0, 0, true], 'then', 'a', 'await', 'async', 'bound', 'caught', 'next', 'caught', 'caught',
  'caught', 8, 'caught', 58, 'caught', 108, 'caught', 158, 'a1', 'a2', 'a3', 'await2', 'async2', 'after throw'];
async function check(schedule) {
  log.length = errors.length = 0;
  schedule(round);
  await new Promise(resolve => setTimeout(resolve, 20));
  assert.deepStrictEqual(log, expected);
  assert.deepStrictEqual(errors.map(([error]) => error).toSpliced(2, 1), ['one', undefined, 7, 57, 107, 157]);
  assert.match(errors[2][0], /^Class constructor .*cannot be invoked without 'new'$/);
  assert.ok(errors.every(([, origin]) => origin === 'uncaughtException'));
}
await check(run => run());
await check(run => setTimeout(run, 1));
await check(run => setImmediate(run));

for (const bad of [undefined, null, 1, 'x', {}]) assert.throws(() => queueMicrotask(bad), { code: 'ERR_INVALID_ARG_TYPE' });
assert.deepStrictEqual([queueMicrotask.name, queueMicrotask.length], ['queueMicrotask', 1]);

// A job queued before the first storage exists has no store. Later ones do.
const seen = [];
queueMicrotask(() => seen.push(storage.getStore()));
const storage = new AsyncLocalStorage();
storage.run(1, () => queueMicrotask(() => seen.push(storage.getStore())));
await 0;
await 0;
assert.deepStrictEqual(seen, [undefined, 1]);
await check(run => storage.run(2, run));

// Jobs that requeue themselves forever must still yield to termination.
const spin = 'const f = () => queueMicrotask(f); f();';
for (const code of [spin, `setTimeout(() => { ${spin} }, 1)`, 'setTimeout(async () => { for (;;) await 0; }, 1)']) {
  const worker = new Worker(code, { eval: true });
  await once(worker, 'online');
  await new Promise(resolve => setTimeout(resolve, 50));
  assert.strictEqual(await worker.terminate(), 1);
}
console.log('ok');
