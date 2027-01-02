// byteLength of a DataView and of a typed array, of some that lost their buffer, and of something else with that name. It changes the getter at the end, so it may give up
class Writer { constructor(v) { this.view = v; this.pos = 0; } room(n) { const need = this.pos + n; if (this.view.byteLength < need) this.view = new DataView(new ArrayBuffer(need * 2)); this.pos = need; return this.view.byteLength; } }
const w = new Writer(new DataView(new ArrayBuffer(8))); let t = 0; for (let i = 0; i < 300; i++) t += w.room(i % 9); console.log(t);
const len = x => { try { return x.byteLength; } catch (e) { return e.constructor.name; } };
const gone = new Uint8Array(16), view = new DataView(gone.buffer, 4); console.log(len(gone), len(view)); if (typeof structuredClone === 'function') structuredClone(gone.buffer, { transfer: [gone.buffer] }); console.log(len(gone), len(view));
for (const x of [new Float64Array(3), new DataView(new ArrayBuffer(5), 2), new ArrayBuffer(7), { byteLength: 'mine' }, 'text', Object.assign(new Uint8Array(4), { extra: 1 })]) console.log(len(x));
Object.defineProperty(DataView.prototype, 'byteLength', { get() { return -1; }, configurable: true }); console.log(len(new DataView(new ArrayBuffer(5))), w.view.byteLength);
