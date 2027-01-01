// Functions used as classes, with something on their prototypes that a symbol names.
var P = function P(l) { this.l = l; this.at = 0; };
P.prototype.next = function () { return this.at < this.l.length ? { value: this.l[this.at++], done: false } : { value: undefined, done: true }; };
P.prototype[Symbol.iterator] = function () { var me = this; return { next: function () { return me.next(); } }; };
P.prototype[Symbol("own")] = 5;
P.prototype.sum = function () { let t = 0; for (const x of this) t += x; return t; };
let t = 0; for (let k = 0; k < 800; k++) { const p = new P([k, 1, 2]); t += p.sum(); const q = new P([1, k]); t += [...q].length + q.at + p.at; }
console.log(t, typeof new P([])[Symbol.iterator], typeof P.prototype[Symbol.iterator], new P([])[Symbol.asyncIterator], Object.getOwnPropertySymbols(P.prototype).length);
P.prototype[Symbol.iterator] = function* () { yield 100; yield 200; }; console.log(new P([1]).sum(), [...new P([1])].join());
P.prototype[Symbol.toPrimitive] = () => 42; console.log(+new P([]), `${new P([])}`); delete P.prototype[Symbol.iterator];
try { new P([1]).sum(); } catch (e) { console.log(e instanceof TypeError); }
