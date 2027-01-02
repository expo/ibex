// Private names of classes are texts with a mark and a number before them. A program that puts such a text together gets a property like any other.
const mark = n => String.fromCharCode(n), key = (n, i, name) => mark(n) + i + ':' + name;
class A { #x = 42; #m() { return 'm' + this.#x; } get #g() { return 'g'; } static #s = 's'; both() { return [this.#x, this.#m(), this.#g, A.#s].join(); } static has(o) { return #x in o; } }
class B extends A { #x = 7; own() { return this.#x; } }
const a = new A(), b = new B();
for (const o of [a, b, A, B, {}, []]) {
  const found = [];
  for (let n = 1; n < 3; n++) for (let i = 0; i < 4; i++) for (const name of ['', '#x', '#m', '#g', '#s']) { const k = key(n, i, name); if (k in o || o[k] !== undefined || Object.hasOwn(o, k)) found.push(n + '/' + i + name); }
  console.log(found.length, found.join());
}
for (let i = 0; i < 4; i++) for (const n of [1, 2]) { a[key(n, i, '#x')] = 'mine' + i; b[key(n, i, '')] = i; }
console.log(a.both(), b.both(), b.own(), A.has(a), A.has({ [key(1, 0, '#x')]: 1 }));
console.log(Object.keys(a).length, Object.keys(b).length, JSON.stringify(a).length, a[key(1, 0, '#x')], delete a[key(1, 0, '#x')], a.both(), Object.keys(a).map(k => k.slice(1)).join());
const from = JSON.parse('{"\\u00010:#x":1,"\\u00020:#m":2}'); console.log(Object.keys(from).length, Object.values(from).join(), Object.entries({ ...from, y: 3 }).length);
const m = new Map(Object.entries(from)); console.log(m.get(key(1, 0, '#x')), Reflect.ownKeys(Object.assign(new A(), from)).length);
// Dictionaries go by the text. Private fields can be put on any object
class Give { constructor(o) { return o; } }
class P extends Give { #y = 42; static has(o) { return #y in o; } static of(o) { return o.#y; } static to(o, v) { o.#y = v; } }
const other = {}, few = { a: 1 }, list = [1, 2], cold = Object.freeze({ [key(1, 5, '#y')]: 1, [key(1, 4, '#y')]: 1, [key(1, 3, '#y')]: 1 });
for (let i = 0; i < 3; i++) other['k' + i] = i;
const tell = f => { try { return f(); } catch (e) { return e.constructor.name; } };
for (const o of [other, few, list]) for (let i = 0; i < 6; i++) o[key(1, i, '#y')] = 'mine';
for (const o of [cold, other, few, list]) console.log(P.has(o), tell(() => P.of(o)), tell(() => P.to(o, 1)), Object.keys(o).length);
for (const o of [other, few, list]) {
  new P(o); const l = [P.has(o), P.of(o)]; P.to(o, 43);
  for (let i = 0; i < 6; i++) { l.push(o[key(1, i, '#y')]); delete o[key(1, i, '#y')]; }
  console.log(l.join(), P.of(o), Object.keys(o).length, tell(() => new P(o)));
}
