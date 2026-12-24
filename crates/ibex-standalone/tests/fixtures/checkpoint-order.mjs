// The host skips an empty checkpoint. Work queued from every kind of callback must still run in Node's order.
// @ref LLP 0019.003#4-scheduling — the host reads the queue lengths before it enters JavaScript
import assert from 'node:assert';
import { createHook, AsyncResource } from 'node:async_hooks';
import fs from 'node:fs';

const log = [];
const note = name => () => log.push(name);
const turn = (label, start) => new Promise(resolve => start(() => {
  log.push(label);
  process.nextTick(() => { log.push(label + ':tick'); Promise.resolve().then(() => { log.push(label + ':job'); process.nextTick(note(label + ':late')); }); });
  Promise.resolve().then(note(label + ':first'));
  setImmediate(resolve);
}));
for (let i = 0; i < 3; i++) {
  await turn('timer', f => setTimeout(f, 0));
  await turn('immediate', f => setImmediate(f));
  await turn('file', f => fs.stat('.', f));
}
const expected = ['timer', 'immediate', 'file'].flatMap(l => [l, l + ':tick', l + ':first', l + ':job', l + ':late']);
assert.deepStrictEqual(log, [...expected, ...expected, ...expected]);

// Only a promise job queues the tick, so the first check finds nothing.
log.length = 0;
await new Promise(resolve => setTimeout(() => Promise.resolve().then(() => process.nextTick(() => { log.push('tick'); resolve(); })), 0));
assert.deepStrictEqual(log, ['tick']);

// A tick can throw, queue more ticks and run code in a new module, inside one drain or across several.
log.length = 0;
const caught = [];
process.on('uncaughtException', e => caught.push(e.message));
for (let i = 0; i < 3; i++) await new Promise(resolve => setTimeout(() => {
  process.nextTick(() => {
    process.nextTick(() => { log.push('second'); process.nextTick(() => { log.push('third'); setImmediate(resolve); }); });
    log.push((0, eval)('process.nextTick(() => {}); Promise.resolve().then(() => {}); "first"'));
    throw new Error('tick ' + i);
  });
}, 0));
process.removeAllListeners('uncaughtException');
assert.deepStrictEqual(log, Array(3).fill(['first', 'second', 'third']).flat());
assert.deepStrictEqual(caught, ['tick 0', 'tick 1', 'tick 2']);

// A rejection with no tick queued is still reported.
const reported = new Promise(resolve => process.once('unhandledRejection', e => resolve(e.message)));
setTimeout(() => { Promise.reject(new Error('late')); }, 0);
assert.strictEqual(await reported, 'late');

// So is a destroy hook with no tick queued.
const destroyed = await new Promise(resolve => {
  const hook = createHook({ destroy(id) { if (id === resource?.asyncId()) { hook.disable(); resolve(true); } } }).enable();
  let resource = new AsyncResource('Example');
  setTimeout(() => resource.emitDestroy(), 0);
});
assert.strictEqual(destroyed, true);
console.log('ok');
