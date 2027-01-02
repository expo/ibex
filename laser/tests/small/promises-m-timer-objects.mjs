// What a timer can do.
const log = [];
const far = setTimeout(() => log.push("wrong"), 100000); far.unref();
const im = setImmediate(() => log.push("wrong too")); clearImmediate(im);
const t = setTimeout(() => log.push("t"), 1); console.log(typeof t, t.hasRef(), t.unref() === t, t.hasRef(), t.ref() === t, t.hasRef(), t.refresh() === t);
clearTimeout(); clearTimeout(null); clearTimeout(undefined); clearTimeout({}); clearTimeout("x"); clearTimeout(-1); clearInterval(NaN);
for (const bad of [undefined, null, 5, "f", {}]) for (const f of [setTimeout, setInterval, setImmediate, queueMicrotask, process.nextTick]) try { f(bad); log.push("no error"); } catch (e) { log.push(e.name); }
const gone = setTimeout(() => log.push("wrong 3"), 1); setTimeout(() => clearTimeout(gone2), 1); const gone2 = setTimeout(() => log.push("wrong 4"), 1); clearTimeout(gone);
setTimeout(() => { console.log(log.join(" ")); const i = setInterval(() => { console.log("twice"); i.unref(); }, 1); }, 20);
