// Classes that extend a function of the old sort, as those of React do.
const empty = {};
const queue = { names: [], push(o, what) { this.names.push(what + ":" + o.constructor.name); } };
function Component(props, context, updater) {
  this.props = props;
  this.context = context;
  this.refs = empty;
  this.updater = updater || queue;
}
Component.prototype.isComponent = {};
Component.prototype.level = 1;
Component.prototype.setState = function (part, done) {
  if (typeof part !== "object" && typeof part !== "function" && part != null) throw Error("no state");
  this.updater.push(this, "set");
  this.state = Object.assign({}, this.state, typeof part === "function" ? part(this.state) : part);
  if (done) done.call(this);
};
Component.prototype.describe = function () { return "component " + this.constructor.name + " " + this.level; };
function Dummy() {}
Dummy.prototype = Component.prototype;
function Pure(props, context, updater) {
  this.props = props;
  this.context = context;
  this.refs = empty;
  this.updater = updater || queue;
}
const proto = (Pure.prototype = new Dummy());
proto.constructor = Pure;
Object.assign(proto, Component.prototype);
proto.isPure = true;

class Label extends Component {
  constructor(props) { super(props); this.state = { n: 0 }; }
  render() { return `<${this.props.text}:${this.state.n}>`; }
}
class Count extends Pure {
  state = { n: 10 };
  add = (k) => { this.setState((s) => ({ n: s.n + k })); return this.state.n; };
  render() { return "count " + this.state.n + " " + this.props.text; }
  describe() { return "own " + super.describe(); }
}
class Deep extends Count {
  constructor(props) { super(props); this.more = props.more; }
  render() { return super.render() + " +" + this.more; }
}
class Plain extends Component { render() { return "plain " + this.props.text + " " + this.state; } }

function work(rounds) {
  const l = [new Label({ text: "a" }), new Count({ text: "b" }), new Deep({ text: "c", more: 7 }), new Plain({ text: "d" })];
  let s = "";
  for (let i = 0; i < rounds; i++) {
    for (const x of l) {
      if (x.isPure && x.add) x.add(i & 3); else x.setState({ n: i });
      s = x.render();
      if (i % 500 === 0) console.log(i, s, x.describe(), x.level, x.isPure === true, x.refs === empty);
    }
  }
  return l;
}
const l = work(2001);
console.log(queue.names.length, queue.names[1], queue.names[2]);
for (const x of l) {
  console.log(x instanceof Component, x instanceof Pure, x instanceof Count, x.constructor.name, Object.keys(x).join());
  console.log(Object.getPrototypeOf(Object.getPrototypeOf(x)) === (x instanceof Deep ? Count.prototype : x instanceof Pure ? Pure.prototype : Component.prototype));
}
console.log(Object.getPrototypeOf(Label) === Component, Object.getPrototypeOf(Count) === Pure, Label.prototype.isComponent === Component.prototype.isComponent);
console.log(typeof Label.prototype.setState, "setState" in l[0], Object.hasOwn(l[0], "setState"), Label.length, Label.name);
try { l[0].setState(5); } catch (e) { console.log(e.message); }
try { Label(); } catch (e) { console.log(e instanceof TypeError); }

// A class that is made more than once, and so has no form of its own.
function make(k) { return class Made extends Component { constructor(p) { super(p); this.k = k; } render() { return this.k + this.props.text + this.level; } }; }
const [A, B] = [make(1), make(2)];
for (let i = 0; i < 300; i++) { const a = new A({ text: "x" }), b = new B({ text: "y" }); if (i % 100 === 0) console.log(a.render(), b.render(), a.describe(), a instanceof Component, a instanceof B); }

// The function itself is still one.
const c = new Component({ text: "z" }); c.setState({ q: 1 }); console.log(c.state.q, c.describe(), Object.keys(c).join());
const borrowed = { constructor: { name: "nobody" }, level: 5 }; Component.call(borrowed, 1, 2, queue); console.log(borrowed.props, Component.prototype.describe.call(borrowed));

// A parent that gives another object.
function Other(x) { this.a = x; if (x > 2) return { a: "other", b: x }; }
Other.prototype.get = function () { return this.a; };
class Sub extends Other { constructor(x) { super(x); this.c = x * 2; } }
for (let i = 1; i < 5; i++) { const s = new Sub(i); console.log(s.a, s.b, s.c, s instanceof Sub, typeof s.get); }

// Changes that come late.
Component.prototype.level = 2;
console.log(l.map((x) => x.level).join(), new Label({ text: "e" }).describe());
Component.prototype.describe = function () { return "changed " + this.level; };
console.log(l.map((x) => x.describe()).join("; "));
Component.prototype.extra = function () { return "extra"; };
console.log(l[0].extra(), l[1].extra(), new Plain({ text: "f" }).extra());
work(3).forEach((x) => console.log(x.render(), x.describe()));
