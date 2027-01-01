// Getters that an instance gets of its own, constants in every object of a kind, and what classes do not have.
function Component(p) { this.props = p; this.state = null; } Component.prototype.isReactComponent = {};
class List extends Component {
  constructor(p) { super(p); this.reads = 0; if (p.watch) this.watch(); }
  watch() { const that = this; let { props } = this; Object.defineProperty(this, "props", { get() { that.reads++; return props; }, set(v) { props = v; }, configurable: true }); }
  size() { return this.props ? this.props.items.length + (this.props.extra ?? 0) : 0; }
}
class Plain extends Component { static contextType = "ctx"; size() { return this.props.items.length; } }
class Sub extends List { static getDerivedStateFromProps = (p) => p.items.length; }
const all = []; for (let i = 0; i < 12; i++) all.push(new [List, Plain, Sub][i % 3]({ items: [1, 2, 3].slice(i % 4), watch: i % 2, extra: i })); let sum = 0;
function look(c) { const t = c.constructor; return [t.contextType, typeof t.getDerivedStateFromProps, t.nothing, typeof t.prototype.isReactComponent, t.prototype === Object.getPrototypeOf(c), t.name].join(); }
for (let r = 0; r < 60; r++) { for (const c of all) sum += c.size(); if (r % 10 === 0) for (const c of all) c.props = { items: [r], watch: true }; if (r === 30) all[1].props.extra = 100; if (r === 40) delete all[3].props; if (r === 41) all[3].props = { items: [1, 2] }; if (r === 45) Object.defineProperty(all[5], "props", { value: { items: "abcd" }, writable: true }); }
console.log(sum, all.map((c) => c.reads).join());
let s = ""; for (let r = 0; r < 40; r++) { const t = all.slice(0, 3).map(look).join(";"); if (r === 10) List.nothing = "own"; if (r === 20) Component.nothing = "above"; if (r === 25) Function.prototype.contextType = "all"; if (r === 30) { delete Function.prototype.contextType; List.contextType = 7; } if (r === 35) Object.setPrototypeOf(Plain, { nothing: "other" }); if (t !== s) console.log(r, s = t); }
// A name that all objects of a kind have with the same value.
function spec(n) { const o = { kind: "spec", mirror: null, isOn: true, n }; if (n % 3 === 0) o.fixed = "always"; if (n % 5 === 0) o.other = n; return o; }
const keys = ["kind", "mirror", "isOn", "n", "fixed", "other", "toString", "absent"], specs = Array.from({ length: 30 }, (_, i) => spec(i)); const pick = (o, k) => o[k];
let out = ""; for (let r = 0; r < 20; r++) for (const o of specs) for (const k of keys) { const v = pick(o, k); if (r === 19 && o.n < 7) out += typeof v === "function" ? "f" : v; }
Object.prototype.fixed = "proto"; for (const o of specs.slice(0, 4)) out += pick(o, "fixed"); delete Object.prototype.fixed; for (const o of specs.slice(0, 4)) out += pick(o, "fixed"); console.log(out);
