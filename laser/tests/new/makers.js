// Functions that are only there for `new`, from before there were classes.
'use strict';
let made = 0;
const before = new Early(3); // Hoisted, so this works.
function Early(x) { this.x = x; this.next = null; made++ }
function Node(tag, props, key) {
  this.tag = tag, this.key = key, this.child = this.sibling = this.parent = null, this.index = 0;
  this.props = props;
  if (tag === 7) return;
  this.flags = tag * 2;
  if (new.target !== undefined) this.made = true;
}
function make(tag, props, key) { return new Node(tag, props, key) }
function Odd(n) { if (n > 2) return { other: n }; this.n = n }
function Loop(n) { this.f = () => this.n + arguments.length; this.n = n }
function Twice(n) { this.n = n } // Also used as a value, so it stays a function.
Twice.prototype.get = function () { return this.n };
function build(depth) {
  const root = make(depth, { depth }, 'k' + depth);
  let last = null;
  for (let i = 0; i < 3 && depth > 0; i++) { const c = build(depth - 1); c.parent = root; c.index = i; if (last) last.sibling = c; else root.child = c; last = c }
  return root;
}
function count(n) { let s = 0; for (let x = n; x; x = x.sibling) s += x.index + x.tag + (x.flags ?? 100) + x.props.depth + count(x.child); return s }
console.log(before, made, count(build(5)));
console.log(make(1, { a: 1 }, 'x'), make(7, null, 'y').flags, Object.keys(make(7, null, 'y')).join());
console.log(new Odd(1), new Odd(5), new Loop(4).f(), new Loop(4, 5, 6).f(), new Twice(8).get(), new Twice(1) instanceof Twice);
const m = make(2, {}, 'z'); console.log(m.constructor.name, m.constructor.length, typeof m.constructor, Object.getPrototypeOf(m) === m.constructor.prototype, m.toString(), JSON.stringify(m), 'nothing' in m, m.nothing);
for (const k in m) made += k.length; console.log(made);
try { new Node(1, null.x, 2) } catch (e) { console.log(e instanceof TypeError) }
m.late = 5; console.log(m.late, Object.keys(m).length);
{ function Inner(a) { this.a = a } console.log(new Inner(1), new Inner('s').a) }
function outer(q) { function Local(a) { this.a = a + q } return new Local(1) } console.log(outer(1), outer(2).a);
