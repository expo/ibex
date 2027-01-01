// Objects that put getters and setters on themselves in their constructor, as some React components do.
class Base { constructor(props) { this.props = props; this.n = 0; } get twice() { return this.n * 2; } }
class Safe extends Base {
  busy = false;
  constructor(props) { super(props); this.hook(); }
  hook() {
    const that = this; let { props, state } = this;
    Object.defineProperty(this, 'props', { get() { if (that.busy) throw new Error('busy props'); return props; }, set(x) { props = x; } });
    Object.defineProperty(this, 'state', { get() { if (that.busy) throw new Error('busy state'); return state; }, set(x) { state = x; } });
  }
}
class List extends Safe {
  constructor(props) { super(props); this.state = { first: 0, last: props.count }; this.cells = []; this.onLayout = (e) => { this.n += e; }; }
  render() { const { count, step } = this.props; for (let i = this.state.first; i < this.state.last; i += step) { this.n++; this.cells.push(i * count); } return this.cells.length; }
}
class Plain extends Base { constructor(p) { super(p); this.state = null; } render() { return this.props.count; } }
const flags = (o, k) => { const d = Object.getOwnPropertyDescriptor(o, k); return d ? [typeof d.get, typeof d.set, d.enumerable, d.configurable, 'value' in d].join() : 'none'; };
let total = 0;
for (let round = 0; round < 40; round++) {
  const all = [new List({ count: 6, step: 2 }), new Plain({ count: 3 }), new List({ count: 4, step: 1 })];
  for (const x of all) { total += x.render(); x.props = { count: 2, step: 1 }; if (x.onLayout) x.onLayout(5); total += x.n + x.twice + x.props.count; }
}
console.log(total);
const l = new List({ count: 5, step: 1 }); l.render();
console.log(Object.keys(l).join(), Object.getOwnPropertyNames(l).join(), flags(l, 'props'), flags(l, 'state'), flags(l, 'n'));
console.log('props' in l, 'state' in l, l.hasOwnProperty('state'), Object.hasOwn(l, 'props'), l.propertyIsEnumerable('state'), l.propertyIsEnumerable('props'));
const c = { ...l }; console.log(Object.keys(c).join(), flags(c, 'props'), c.state, c.n); const { props, n, ...rest } = l; console.log(JSON.stringify(props), n, Object.keys(rest).join());
console.log(JSON.stringify(l), Object.entries(l).length, Object.values(l)[0].count, Object.assign({}, l).props.step);
const seen = []; for (const k in l) seen.push(k); console.log(seen.join());
l.state = { first: 1, last: 2 }; l.props = undefined; console.log(l.props, l.state.last, JSON.stringify(l));
l.busy = true; for (const f of [() => l.props, () => l.state, () => ({ ...l }), () => JSON.stringify(l), () => { const { state } = l; return state; }, () => l['pro' + 'ps']]) { try { console.log(f()); } catch (e) { console.log(e.message); } } l.busy = false;
try { delete l.state; console.log('gone'); } catch (e) { console.log(e.constructor.name, 'state' in l); } try { console.log(delete l.props, 'props' in l, l.props); } catch (e) { console.log(e.constructor.name, 'props' in l); }
l.props = 7; console.log(typeof l.props, Object.keys(l).join());
try { Object.defineProperty(l, 'state', { value: 1 }); } catch (e) { console.log(e.constructor.name); }
class Once { constructor(v) { this.a = 1; this.v = v; Object.defineProperty(this, 'a', { get: () => this.v * 2, enumerable: true, configurable: true }); } }
const o = []; for (let i = 0; i < 30; i++) o.push(new Once(i)); let s = 0; for (const x of o) s += x.a; console.log(s, flags(o[3], 'a'), JSON.stringify(o[4]));
Object.defineProperty(o[5], 'a', { value: 'plain', writable: true }); o[5].a += '!'; console.log(o[5].a, flags(o[5], 'a'), o[6].a); (function () { 'use strict'; try { o[7].a = 1; console.log('set'); } catch (e) { console.log(e.constructor.name, o[7].a); } })();
delete o[8].a; console.log(o[8].a, 'a' in o[8], Object.keys(o[8]).join()); o[8].a = 5; console.log(o[8].a, Object.keys(o[8]).join()); Object.freeze(o[9]); console.log(o[9].a, Object.isFrozen(o[9]), flags(o[9], 'a')); o[10].extra = 1; console.log(o[10].a, Object.keys(o[10]).join(), flags(o[10], 'a'));
const p = Object.create(o[11]); console.log(p.a, 'a' in p, Object.hasOwn(p, 'a')); Object.setPrototypeOf(o[12], Plain.prototype); console.log(o[12].a, o[12] instanceof Plain, o[12] instanceof Once);
let made = 0; for (let i = 0; i < 3000; i++) { const x = new Once(i); x.junk = null; made += x.a; if (i % 1000 === 0) o.push(x); } console.log(made, o[o.length - 1].a);
