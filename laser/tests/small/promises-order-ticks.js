// Which comes first: ticks, jobs, timers and immediates, after the program and after each timer.
const log = []; const L = (x) => log.push(x);
setTimeout(() => { L("t1"); process.nextTick(() => { L("t1 tick"); Promise.resolve().then(() => L("t1 tick job")); process.nextTick(() => L("t1 tick tick")); }); Promise.resolve().then(() => { L("t1 job"); process.nextTick(() => L("t1 job tick")); queueMicrotask(() => L("t1 job job")); }); }, 0);
setTimeout(() => { L("t2"); Promise.resolve().then(() => { L("t2 job"); process.nextTick(() => L("t2 job tick")); }).then(() => L("t2 job 2")); }, 0);
process.nextTick(() => { L("tick"); Promise.resolve().then(() => L("tick job")); process.nextTick(() => L("tick tick")); });
Promise.resolve().then(() => { L("job"); process.nextTick(() => L("job tick")); }).then(() => L("job 2"));
setTimeout(() => {
  setImmediate(() => { L("i1"); process.nextTick(() => L("i1 tick")); Promise.resolve().then(() => L("i1 job")); setImmediate(() => { L("i3"); setTimeout((a, b, c) => { L("t3 " + a + b + c); console.log(log.join("\n")); }, 0, 1, 2, 3); }); });
  setImmediate((a, b) => { L("i2 " + a + b); }, 1, 2);
}, 5);
