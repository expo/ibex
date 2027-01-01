// Node 24.24.0
// How the name of a class and its tag go together
const tagged = (name, tag, base = Object) => { const C = { [name]: class extends base { get [Symbol.toStringTag]() { return tag; } } }[name]; return new C(); };
for (const [name, tag] of [["List", "List"], ["List", "Some.List"], ["List", "a.b.List"], ["List", ".List"], ["List", "x.List."], ["List", "Lis"], ["List", "FooList"], ["FooList", "List"], ["Football", "Foo"], ["b.List", "a.b.List"], ["a.List", "a.List"], ["List", ""], ["List", "."], ["List", ".."], ["", "x."], ["", ""], ["Object", "Object"], ["Object", "x.Object"], ["Map", "Map"]])
  for (const base of [Object, Map, Set, Array, Date, RegExp, Uint8Array, Error, Promise, ArrayBuffer]) {
    let x; try { x = base === ArrayBuffer ? tagged(name, tag, class ArrayBuffer2 extends ArrayBuffer { constructor() { super(2); } }) : base === Promise ? tagged(name, tag, class P extends Promise { constructor() { super(() => {}); } }) : base === Date ? tagged(name, tag, class D extends Date { constructor() { super(0); } }) : tagged(name, tag, base); } catch (e) { console.log(name, tag, base.name, String(e)); continue; }
    if (base === Error) x.stack = "Error: short";
    console.log(name, tag, base.name, x, { a: { b: { c: x } } });
  }
for (const base of [Map, Set, Array, Date]) { const x = Reflect.construct(base, base === Date ? [0] : []); Object.setPrototypeOf(x, null); console.log(x); x[Symbol.toStringTag] = "T"; console.log(x); }
class MyMap extends Map {} class MySet extends Set {} console.log(new MyMap([[1, 2]]), new MySet([1]), { a: { b: { c: new MySet([1]) } } }, new MyMap().entries());
