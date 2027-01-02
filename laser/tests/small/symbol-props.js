// Properties whose names are symbols that a program makes once, on objects that compiled code knows.
const clean = Symbol("clean"), mark = Symbol("mark"), none = Symbol();
let late;
class Node { constructor(n) { this.name = n; this[clean] = false; this[mark] = n * 2; if (n > 2) this[none] = "big" } touch() { this[clean] = !this[clean]; return this[mark] + (this[none] ?? "-") } }
class Leaf extends Node { constructor(n) { super(n); this.leaf = true } }
const text = (o) => Object.getOwnPropertySymbols(o).map((s) => String(s.description)).join() + "|" + Object.keys(o).join() + "|" + JSON.stringify(o) + "|" + Reflect.ownKeys(o).length;
for (const n of JSON.parse("[1,2,3,4]")) {
  const o = n % 2 ? new Node(n) : new Leaf(n);
  console.log(o.touch(), o[clean], text(o), o); const c = { ...o, x: 1 }; console.log(c[mark], c[clean], text(c), Object.assign({}, o)[mark]);
  const { [mark]: m, ...rest } = o; console.log(m, text(rest)); let k = ""; for (const p in o) k += p; console.log(k, mark in o, none in o, Object.hasOwn(o, mark), o.hasOwnProperty(none));
  if (n === 3) { delete o[clean]; console.log(text(o), o[clean]) } if (n === 4) { o.extra = 1; o[Symbol.for("other")] = 2; console.log(text(o), o[mark], o) }
}
const plain = { a: 1 }; plain[mark] = "first"; plain[mark] += "!"; console.log(plain[mark], text(plain), plain);
const read = (o, k) => o[k]; console.log(read(plain, mark), read(plain, "a"), read(new Node(9), mark), read(plain, late), read(plain, none));
const useLate = (o) => { o[late] = 1; return o[late] }; console.log(useLate({ z: 1 })); late = Symbol("late"); const z = { z: 1 }; console.log(useLate(z), text(z));
function make() { const s = Symbol("each"); const o = { q: 1 }; o[s] = 2; return [s, o] } const [s1, o1] = make(), [s2, o2] = make(); console.log(o1[s1], o1[s2], o2[s2], s1 === s2);
Object.defineProperty(plain, mark, { value: 7, enumerable: false }); console.log(plain[mark], text({ ...plain })); Object.freeze(z); try { z[late] = 5 } catch (e) { console.log(e.name) } console.log(z[late]);
