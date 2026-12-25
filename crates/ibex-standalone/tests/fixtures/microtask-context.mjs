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
process.on('unhandledRejection', e => typeof e === 'string' ? see(e) : log.push(['rejected', e.message, a.getStore()]));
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
// a job settles its promise in its own context, that of the `then` or the `resolve` that queued it
const seen = [], see = name => { seen.push(`${name}:${a.getStore()}`); };
const late = reason => { let reject; const p = new Promise((_, r) => { reject = r; }); setTimeout(() => a.run('late', reject, reason)); return p; };
const afterReport = (name, queue) => { process.once('unhandledRejection', () => { a.run(name, queue); a.enterWith('stale'); }); Promise.reject('report'); };
const settle = {
  through: () => { Promise.reject('through').then(() => {}).then(() => {}); late('throughLate').finally(() => {}); },
  thrown: () => { Promise.resolve().then(() => { throw 'thrown'; }); },
  returned: () => { Promise.resolve().then(() => late('returned')); },
  adopted: () => { new Promise(r => r(late('adopted'))); (async () => late('adoptedAsync'))(); },
  thenable: () => { Promise.resolve().then(() => ({ then(r) { see('then'); r(); } })); },
  getter: () => { Promise.resolve().then(() => ({ get then() { see('getter'); a.enterWith('leak'); } })); },
  proxy: () => { Promise.resolve().then(() => new Proxy([], { get() { see('proxy'); } })); },
  deep: () => { const m = new Map(); Object.defineProperty(m, 'then', { get() { see('deep'); throw 'deepThrow'; } }); Promise.resolve().then(() => m); },
  // The promise settles in the context at the end of the callback.
  entered: () => { Promise.resolve().then(() => { a.enterWith('in'); throw 'enteredThrow'; }); },
  enteredReturn: () => { Promise.resolve().then(() => { a.enterWith('in'); return Promise.reject('enteredReturn'); }); },
  enteredThen: () => { Promise.resolve().then(() => { a.enterWith('in'); return { get then() { see('enteredGetter'); a.enterWith('get'); return () => { see('enteredThen'); throw 'enteredThenThrow'; }; } }; }); },
  // The functions of a subclass run in that context too.
  enteredSubclass: () => { class P extends Promise { constructor(f) { super((_, no) => f(_, e => { see('subclass'); no(e); })); } } P.resolve().then(() => { a.enterWith('in'); throw 'subclassThrow'; }); },
  scoped: () => { Promise.resolve().then(() => { a.run('in', () => {}); new AsyncResource('X').runInAsyncScope(() => a.enterWith('in')); throw 'scoped'; }); },
  // A thenable can settle it in another context.
  foreign: () => { Promise.resolve().then(() => ({ then(_, no) { a.run('in', no, 'foreign'); } })); },
  foreignLate: () => { Promise.resolve().then(() => ({ then(yes) { Promise.resolve().then(() => a.run('late', yes, { get then() { see('foreignGetter'); throw 'foreignLate'; } })); } })); },
  // A report that changes the context does not affect the next job.
  reportJob: () => afterReport('job', () => { Promise.resolve().then(() => { throw 'afterReport'; }); }),
  reportRead: () => afterReport('read', () => { const o = {}; Promise.resolve(o).then(); Object.defineProperty(o, 'then', { get() { throw 'afterReport'; } }); }),
};
for (const name in settle) { a.run(name, settle[name]); await wait(); }
see('outside');
log.push(['settled', ...seen]);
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
  ["settled","through:through","throughLate:through","thrown:thrown","returned:returned","adopted:adopted","adoptedAsync:adopted",
    "then:thenable","getter:getter","proxy:proxy","deep:deep","deepThrow:deep",
    "enteredThrow:in","enteredReturn:in","enteredGetter:in","enteredThen:get","enteredThenThrow:get","subclass:in","subclassThrow:in","scoped:scoped",
    "foreign:in","foreignGetter:late","foreignLate:late","report:reportJob","afterReport:job","report:reportRead","afterReport:read","outside:undefined"],
  ["ERR_INVALID_ARG_TYPE","v"],
  ["then","v"],
  ["hooks",true,true,true,"b","a"],
];
process.removeAllListeners('uncaughtException'); // the listener above would hide a failure
assert.deepStrictEqual(JSON.parse(JSON.stringify(log)), expected);
console.log("ok");
