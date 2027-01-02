const odd = true; // may give up
// Changes after which no compiled code may be entered any more: a prototype that a loop counts on, and a regular expression with a property of its own.
class Range { constructor(a, b) { this.a = a; this.b = b; } [Symbol.iterator]() { return new Steps(this.a, this.b); } }
class Steps { constructor(a, b) { this.i = a; this.b = b; } next() { return this.i < this.b ? { done: false, value: this.i++ } : { done: true, value: undefined }; } }
class P { constructor(i) { this.o = { a: i, b: "b" + i }; this.r = /b(\d)/g; } }
const total = it => { let s = 0; for (const x of it) s += x; return s; };
const read = p => { const m = p.r.exec(p.o.b ?? ""); p.r.lastIndex = 0; return p.o.a + (m ? +m[1] : 0) + (p.r.k ?? 1); };
const work = n => { let s = 0; for (let i = 0; i < n; i++) { const p = new P(i); if (odd && i === 50) p.r.k = 5; if (odd && i === 60) p.o = /x/g; if (odd && i === 60) p.o.a = 7; s += read(p); s += total(new Range(0, i % 7)); } return s; };
console.log(work(300));
if (odd) { Steps.prototype.next = function () { return this.i-- > 0 ? { done: false, value: 2 } : { done: true }; }; console.log(total(new Range(4, 0)), total(new Range(0, 9))); }
console.log(work(300));
