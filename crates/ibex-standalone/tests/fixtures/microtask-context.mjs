// A microtask runs in the async context it was queued in, whichever path queues it.
// @ref LLP 0019.003#43-async-context — each tracked microtask has its own frame
import assert from 'node:assert';
import { AsyncLocalStorage, AsyncResource, createHook, executionAsyncId, triggerAsyncId } from 'node:async_hooks';
const log = [], a = new AsyncLocalStorage(), b = new AsyncLocalStorage();
const wait = () => new Promise(r => setTimeout(r, 5));
// stores, nesting, isolation between siblings
a.run(1, () => {
  queueMicrotask(() => { log.push(['m1', a.getStore()]); a.enterWith(9);
    queueMicrotask(() => log.push(['m1.1', a.getStore()]));
    Promise.resolve().then(() => log.push(['m1.p', a.getStore()]));
    process.nextTick(() => log.push(['m1.t', a.getStore()])); });
  queueMicrotask(() => log.push(['m2', a.getStore()]));
  b.run(2, () => queueMicrotask(() => log.push(['m3', a.getStore(), b.getStore()])));
  log.push(['sync', a.getStore()]);
});
queueMicrotask(function (...x) { log.push(['outer', a.getStore(), x.length, this === undefined]); });
await wait();
// ids
const outer = executionAsyncId(); let id, trig;
queueMicrotask(() => { id = executionAsyncId(); trig = triggerAsyncId(); });
await wait();
log.push(['ids', id > 1, id !== outer, trig === outer]);
// a throw reports in the task's caller, and later tasks still run
process.on('uncaughtException', e => log.push(['uncaught', e.message]));
a.run('t', () => { queueMicrotask(() => { throw new Error('boom'); }); queueMicrotask(() => log.push(['after', a.getStore()])); });
await wait(); log.push(['restored', a.getStore()]);
// a rejection keeps its context
process.on('unhandledRejection', e => log.push(['rejected', e.message, a.getStore()]));
a.run('r', () => queueMicrotask(() => { Promise.reject(new Error('rej')); }));
await wait();
// a returned promise is adopted in the context that returned it
a.run('ret', () => {
  const p = Promise.resolve(1), same = async v => v;
  same(p); new Promise(r => r(p));
  Object.defineProperty(p, 'constructor', { get() { log.push(['adopt', a.getStore()]); return Promise; } });
  same(Promise.reject(new Error('returned')));
});
await wait();
// argument errors leave the context usable
a.run('v', () => { try { queueMicrotask(5); } catch (e) { log.push([e.code, a.getStore()]); } Promise.resolve().then(() => log.push(['then', a.getStore()])); });
await wait();
// hooks enabled between queueing and running, and before both
const ev = [], h = createHook({ init(i, t) { if (t === 'Microtask') ev.push('init'); }, before() { ev.push('b'); }, after() { ev.push('a'); }, destroy() { ev.push('d'); } });
queueMicrotask(() => ev.push('run1')); h.enable(); queueMicrotask(() => ev.push('run2'));
await wait(); h.disable();
log.push(['hooks', ev.indexOf('init') >= 0, ev.indexOf('init') < ev.indexOf('run1'), ev.indexOf('run1') < ev.indexOf('run2'), ev[ev.indexOf('run2') - 1], ev[ev.indexOf('run2') + 1]]);
const expected = [
  ["sync",1],
  ["m1",1],
  ["m2",1],
  ["m3",1,2],
  ["outer",null,0,true],
  ["m1.1",9],
  ["m1.p",9],
  ["m1.t",9],
  ["ids",true,true,true],
  ["uncaught","boom"],
  ["after","t"],
  ["restored",null],
  ["rejected","rej","r"],
  ["adopt","ret"],
  ["adopt","ret"],
  ["rejected","returned","ret"],
  ["ERR_INVALID_ARG_TYPE","v"],
  ["then","v"],
  ["hooks",true,true,true,"b","a"],
];
assert.deepStrictEqual(JSON.parse(JSON.stringify(log)), expected);
console.log("ok");
