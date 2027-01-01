// What `this` is in the function of a timer, and what one can do with it there.
const log = []; let n = 0, soon;
const t = setInterval(function (a, b) { log.push("interval", this === t, a, b); if (++n === 3) { clearInterval(this); setTimeout(more, 20); } }, 0, 1, 2);
const u = setTimeout(function () { log.push("timeout", this === u, typeof this.hasRef()); this.unref(); this.ref(); }, 0); const w = setImmediate(function () { "use strict"; soon = this === w; });
queueMicrotask(function () { "use strict"; log.push("job", this); }); process.nextTick(function () { "use strict"; log.push("tick", this); });
// Only when the first one has ended, or both count past what they wait for on a Mac that stops for 20 ms, and nobody ends.
function more() { const v = setInterval(() => { log.push("again"); if (++n === 6) { clearInterval(v); console.log(soon, log.join(" ")); } }, 1); v.refresh(); }
