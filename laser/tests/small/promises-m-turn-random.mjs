// Timers, immediates, ticks and jobs at random, with ref, unref, refresh and clear, from a seed. All timers have 1 ms, and whoever has asked for one, or is an interval, waits until it is due: so there is only one
// right order. It ends when nothing keeps it running any more.
let seed = 1, steps = 0;
const next = () => (seed = Math.imul(seed ^ seed >>> 15, 2246822519) + 0x9e3779b9 | 0, (seed ^ seed >>> 13) >>> 0), some = n => next() % n;
const all = [], log = [], pick = () => all[some(all.length)] ?? null;
let sum = 0; const say = x => { log.push(x); for (const c of x) sum = Math.imul(sum, 31) + c.charCodeAt(0) | 0; };
function act(timer = false) {
	steps++;
	for (let k = some(4) + (steps < 300); k > 0; k--) {
		const t = pick(), id = all.length;
		switch (some(steps < 2500 ? 16 : 10)) {
			case 0: case 1: if (t) { t.unref(); say("u" + t.hasRef()); } break;
			case 2: if (t) { t.ref(); say("r" + t.hasRef()); } break;
			case 3: if (t?.refresh) { t.refresh(); timer = true; t.done = false; say("R"); } break;
			case 4: if (t) { [clearTimeout, clearImmediate, clearInterval][some(3)](t); say("c" + t.hasRef()); } break;
			case 5: if (t?.close && !t.done) clearTimeout(some(2) ? +t : `${t}`); break;     // one that is over can be found by its number only in Node
			case 6: if (some(9) == 0 && t?.close) t.close(); break;
			case 7: process.nextTick(() => say("tick" + id)); break;
			case 8: queueMicrotask(() => say("job" + id)); break;
			case 9: Promise.resolve().then(() => 1).then(() => { say("then" + id); if (some(3) == 0) process.nextTick(say, "late" + id); }); break;
			case 10: case 11: case 12: timer = true; all.push(setTimeout(function () { this.done = true; say("t" + id + this.hasRef()); act(); }, 1)); break;
			case 13: case 14: all.push(setImmediate(function () { say("i" + id + this.hasRef()); act(); })); break;
			case 15: { timer = true; let n = some(5); all.push(setInterval(function () { say("v" + id + this.hasRef()); if (n-- == 0) clearInterval(this); act(true); }, 1)); }
		}
	}
	if (timer || some(3) == 0) { const s = performance.now(); while (performance.now() - s < 2.1); }
}
for (let i = 0; i < 12; i++) act();
let last = 0; (function look() { console.log(log.length, sum); })();
const wait = setInterval(() => { say("w"); act(true); if (steps > 3000 || ++last > 400) { clearInterval(wait); say("last"); console.log(log.length, sum, log.slice(-5).join()); } if (last % 50 == 0) console.log(last, steps, log.length, sum, log.slice(-5).join()); }, 1);
{ const s = performance.now(); while (performance.now() - s < 2.1); }
