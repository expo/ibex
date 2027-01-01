// Objects of one class where each has a getter and a setter of its own. A write has to go to the setter, also from compiled code.
class M { constructor() { this.n = 0; let p = 1; const that = this; Object.defineProperty(this, 'q', { get() { that.n++; return p }, set(x) { p = x + 1 } }) } }
const show = m => { const d = Object.getOwnPropertyDescriptor(m, 'q'); return typeof d.get + ' ' + typeof d.set + ' ' + d.value + ' ' + d.enumerable };
const put = (o, k, x) => { o[k] = x }, get = (o, k) => o[k];
let a = 0, b = 0, c = 0, last; for (let i = 0; i < 300; i++) { const m = new M(); m.q = 2; a += m.q; put(m, 'q', i); b += get(m, 'q'); c += m.n; last = m }
console.log(a, b, c, show(last), Object.keys(last).join());
// One that only has a getter: the write does nothing, or throws in strict code, as here.
class R { constructor(v) { Object.defineProperty(this, 'r', { get() { return v } }) } }
let threw = 0, sum = 0; for (let i = 0; i < 300; i++) { const r = new R(i); try { r.r = 5 } catch (e) { threw += e instanceof TypeError } sum += r.r }
console.log(threw, sum);
// And one where it is a value first and gets the getter later.
class L { constructor(v) { this.w = v } }
let late = 0, calls = 0; for (let i = 0; i < 300; i++) { const l = new L(i); l.w = i + 1; late += l.w; Object.defineProperty(l, 'w', { get() { return 7 }, set(x) { calls += x }, configurable: true }); l.w = 1; late += l.w }
console.log(late, calls);
