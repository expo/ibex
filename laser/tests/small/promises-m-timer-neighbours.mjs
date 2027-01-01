// What else a program can do with a timer or an immediate: after its turn, in its turn, when it is cleared, and by its number.
const log = [], say = (...x) => log.push(x.map(String).join(" ")), f = () => {};
const names = p => ["refresh", "unref", "ref", "hasRef", "close", Symbol.dispose, Symbol.toPrimitive].map(k => typeof p[k] === "function" ? "+" : "-").join("");
{ const t = setTimeout(f, 5), i = setImmediate(f); say("names", names(t), names(i), t.constructor.name, i.constructor.name, typeof Timeout, typeof Immediate, "id" in t, Object.hasOwn(t, "ref"), Object.getPrototypeOf(t) === Object.getPrototypeOf(setInterval(f, 5).unref())); clearTimeout(t); clearImmediate(i); say("immediate cleared", i.hasRef(), i.ref() === i, i.hasRef()); }
{ const t = setTimeout(() => say("A ran"), 5); clearTimeout(1); clearTimeout("1"); say("A", typeof +t, `${t}` === String(+t), +t === +t); }
for (const [name, end] of Object.entries({
	number: t => clearTimeout(+t), text: t => clearTimeout(String(+t)), template: t => clearInterval(`${t}`), itself: t => clearInterval(t), close: t => t.close(), dispose: t => t[Symbol.dispose](),
	"space in front": t => clearTimeout(" " + +t), "zero in front": t => clearTimeout("0" + +t), "point zero": t => clearTimeout(+t + ".0"), "a bit more": t => clearTimeout(+t + 0.5), "plus": t => clearTimeout("+" + +t),
	box: t => clearTimeout(new Number(+t)), big: t => clearTimeout(BigInt(+t)), list: t => clearTimeout([+t]), object: t => clearTimeout({ id: +t, [Symbol.toPrimitive]: () => +t }), "immediate's": t => clearImmediate(t), "immediate's by number": t => clearImmediate(+t),
	nothing: t => { clearTimeout(); clearTimeout(null); clearTimeout(true); clearTimeout({}); clearTimeout(NaN); clearTimeout(-1); clearTimeout(1e300); clearTimeout(""); clearTimeout("12345678901234567890"); clearImmediate(); clearImmediate(null); clearImmediate({}); clearImmediate(3); clearImmediate("x"); },
	"twice": t => { clearTimeout(t); clearTimeout(t); say("twice", t.hasRef(), t.ref() === t, t.unref().hasRef(), t.refresh() === t); }
})) { const t = setTimeout(() => say(name, "didn't clear it"), 5); end(t); }
{ const i = setImmediate(() => say("clearTimeout leaves an immediate")); clearTimeout(i); clearInterval(i); }
{ const t = setTimeout(() => say("cleared, then refreshed"), 5); clearTimeout(t); t.refresh(); }
{ let n = 0; const t = setTimeout(() => { say("J", ++n, t.hasRef()); if (n < 3) t.refresh(); }, 5); }
{ let n = 0; const t = setTimeout(() => say("K", ++n), 5); setTimeout(() => { const a = +t; t.refresh(); say("K has another number", a !== +t); clearTimeout(+t); }, 20); }
{ let n = 0; const t = setTimeout(() => say("L", ++n), 5); setTimeout(() => { t.refresh(); clearTimeout(+t); }, 20); }
{ let n = 0; const t = setTimeout(() => { say("M", ++n); clearTimeout(t); t.refresh(); say("M", t.hasRef()); }, 5); }
{ let n = 0; const t = setInterval(() => { say("N", ++n, t.hasRef()); t.unref(); say("N", t.hasRef()); if (n == 2) t.close(); }, 5); }
{ let n = 0; const t = setInterval(function () { say("O", ++n, this === t); if (n == 2) clearTimeout(+t); }, 5); }
{ let n = 0; const t = setInterval(() => { say("P", ++n); if (n == 1) t.refresh(); if (n == 3) clearInterval(t); }, 5); }
{ const t = setImmediate(function (...a) { say("Q", this.hasRef(), this === t, a, isNaN(+t), t.ref().hasRef()); }, 1, [2]); say("Q", t.hasRef(), t.unref() === t, t.hasRef(), t.ref().hasRef()); }
{ const t = setTimeout(f, 5).unref(); clearTimeout(t); say("cleared", t.hasRef(), t.ref().hasRef()); }
{ let n = 0; const t = setTimeout((...a) => { say("R", ++n, a, t.hasRef()); }, 5, 1, { a: 2 }); setTimeout(() => t.refresh(), 20); }
{ const t = setTimeout(f, 5).unref(); setTimeout(() => say("over", t.hasRef(), t.ref() === t, t.hasRef(), t.unref().hasRef()), 20); }
for (const ms of [undefined, null, NaN, -5, 0, "3", "x", 0.5, 2 ** 31, Infinity, {}, true]) setTimeout(() => log.push("ms"), ms);
say("lengths", setTimeout.length, setImmediate.length, clearTimeout.length, clearImmediate.length, clearTimeout === clearInterval, clearTimeout === clearImmediate, clearInterval.name);
setTimeout(() => console.log(log.sort().join("\n")), 90);     // sorted, since a timer and an immediate can come in either order
