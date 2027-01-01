// both_shut: what flatMap takes from, while the inner one hears that nobody wants the rest
// Makes much, so that a place that was given back is soon somebody else's.
const kept = []; const mk = () => { for (let i = 0; i < 30; i++) kept[i] = { i, t: "t" + i, l: [i, { i }] }; return kept.length; };
const whole = () => { let n = 0; for (const o of kept) { if (o.t !== "t" + o.i || o.l.length !== 2 || o.l[1].i !== o.i) n++; } return n; };   // how many of them somebody has written over
const end = (v, bad) => ({ v: { v }, i: 0, next() { return { done: false, value: this.v.v + this.i++ }; }, return() { mk(); mk(); console.log("end", this.v.v, this.i); if (bad) throw { v: this.v.v }; return {}; }, [Symbol.iterator]() { return this; } });
const lift = o => Object.setPrototypeOf(o, Iterator.prototype);
for (let k = 0; k < 8; k++) for (const bad of [false, true]) { const h = Iterator.prototype.flatMap.call(end("a" + k), x => end(x + "i", bad)); console.log(h.next().value); try { h.return(); } catch (e) { mk(); console.log("throws", e.v); } console.log(h.next().done); }
console.log(whole());
