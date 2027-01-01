// An object with its own getters, read at places that see other kinds of objects too, and whose value then has a form of its own.
class Comp { constructor(p) { this.props = p; this.log = [] } }
class List extends Comp {
  constructor(p) { super(p); this.hook(); this.state = { cells: { first: 0, last: p.n }, key: null } }
  hook() { const that = this; let { props, state } = this;
    Object.defineProperty(this, "props", { get() { if (that.busy) throw Error("p"); return props }, set(x) { props = x } });
    Object.defineProperty(this, "state", { get() { if (that.busy) throw Error("s"); return state }, set(x) { state = x } }) }
  static next(p, s) { return p.n === s.cells.last ? s : { cells: { first: s.cells.first, last: p.n }, key: "k" + p.n } }
  render() { const { first, last } = this.state.cells; return last - first + this.props.n }
  wait() { const { first, last } = this.state.cells; return this.state.key === null ? first : last }
}
class Text extends Comp { constructor(p) { super(p); this.state = { text: p.text } } render() { return this.state.text.length } }
class None extends Comp { constructor(p) { super(p); this.state = null } render() { return this.props.n } }
const update = (x, p, part) => { const was = x.state; let now = was; if (x.constructor.next) now = x.constructor.next(p, was); if (part) now = Object.assign({}, now, part); x.props = p; x.state = now; return x.render() + (x.state === was ? 0 : 1000) };
let sum = 0;
for (let i = 0; i < 300; i++) {
  const l = [new List({ n: 3 }), new Text({ text: "abc", n: 1 }), new None({ n: 2 }), new List({ n: i % 5 })];
  for (const x of l) { sum += x.render(); sum += update(x, { n: 4, text: "x" }, i % 3 ? null : { text: "longer" }); if (x.wait) sum += x.wait() }
}
console.log(sum);
const l = new List({ n: 2 }), read = x => x.state, both = x => [typeof x.props, typeof x.state, x.state && Object.keys(x.state).join()].join();
console.log(both(l), both(new Text({ text: "t" })), both(new None({ n: 1 })), read(l) === l.state, JSON.stringify(read(l)));
l.busy = true; for (const f of [() => read(l), () => l.render(), () => both(l)]) try { console.log(f()) } catch (e) { console.log(e.message) }
