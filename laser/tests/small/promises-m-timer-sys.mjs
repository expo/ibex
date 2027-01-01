// The timers that the Node modules use inside the engine: one function gets the number of each. In Node the same thing is made of ordinary timers.
const sys = globalThis.__sys?.timerTo ? __sys : (() => {
	let to, ids = 0; const all = new Map();
	return {
		timerTo(f) { to = f; },
		timer(ms, again) { const id = ++ids; all.set(id, ms < 1 ? setImmediate(() => to(id)) : (again ? setInterval : setTimeout)(() => to(id), ms)); return id; },
		timerEnd(id) { const t = all.get(id); clearTimeout(t); clearImmediate(t); },
		timerIdle(id, idle) { const t = all.get(id); if (idle) t?.unref(); else t?.ref(); },
	};
})();
const names = new Map(), seen = [], count = {};
const start = (name, ms, again) => { const id = sys.timer(ms, again); names.set(id, name); return id; };
sys.timerTo((id) => {
	const name = names.get(id) ?? `unknown ${typeof id}`;
	seen.push(name); count[name] = (count[name] ?? 0) + 1;
	if (name === "interval" && count[name] === 3) sys.timerEnd(id);                   // it ends itself
	if (name === "keeps the program") console.log(count["idle interval"], seen.some((x) => x.startsWith("unknown")), seen.length);     // the last thing: the idle interval ends with it
	if (name === "first") { sys.timerEnd(ended); start("from first", 1, false); }
});
for (const [name, ms] of [["not a number", NaN], ["too long", 1e12], ["endless", Infinity], ["with a rest", 1.9], ["one", 1]]) start(name, ms, false);
start("first", 5, false);
const ended = start("ended", 6, false);
sys.timerEnd(start("ended at once", 1, false));
sys.timerEnd(start("ended before its turn", 0, false));
sys.timerEnd(123456789); sys.timerEnd(NaN); sys.timerEnd(undefined); sys.timerIdle(NaN, true);
start("soon", 0, false); start("soon, below 0", -7, false);
start("interval", 2, true);
sys.timerIdle(start("idle interval", 100000, true), true);
sys.timerIdle(start("idle, but not any more", 3, false), true); sys.timerIdle(names.size, false);
const busy = start("keeps the program", 60, false);
setTimeout(() => {
	const order = seen.filter((x) => ["not a number", "too long", "endless", "with a rest", "one", "first", "from first"].includes(x));
	console.log(order.join(", ")); console.log(seen.filter((x) => x.startsWith("soon")).join("; "));
	console.log(count.interval, count.ended, count["ended at once"], count["ended before its turn"], count["idle, but not any more"], busy > 0);
}, 50);
