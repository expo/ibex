// One place in the program, or in the engine, that sees an object, then a built-in constructor with something of its own, and then the object again.
const read = (o) => o.foo, step = (o) => { try { return Iterator.from(o).next().value; } catch (e) { return e.name; } };
const P = { foo: "P" }, plain = Object.create(P), none = Object.create(null), fn = function () { };
none.z = 1; plain.z = 1; delete plain.z; delete none.z;
for (let i = 0; i < 3; i++) for (const C of [EvalError, Map, Promise]) {
  const out = [read(plain), read(none), read(fn)]; C.foo = "own" + i; out.push(read(C), read(plain), read(C), read(none), read(C), read(fn), read(C)); delete C.foo; out.push(read(C), read(plain), read(none)); console.log(out.join());
}
const N = { next() { return { value: "N", done: false }; } }, a = Object.create(N), b = Object.create(null); a.z = b.z = 1; delete a.z; delete b.z;
for (const C of [URIError, WeakMap]) { const out = [step(a), step(b)]; C.next = () => ({ value: "C", done: false }); out.push(step(C), step(a), step(C), step(b), step(C)); delete C.next; out.push(step(C), step(b), step(a)); console.log(out.join()); }
// The same for `return` and @@iterator
const seen = []; const R = { [Symbol.iterator]() { return this; }, next() { return { value: 1 }; }, return() { seen.push("R"); return {}; } };
const leave = (o) => { for (const x of o) break; }; const q = Object.create(R); q.z = 1; delete q.z;
SyntaxError.next = R.next; SyntaxError[Symbol.iterator] = R[Symbol.iterator]; leave(q); leave(SyntaxError); leave(q); SyntaxError.return = () => { seen.push("S"); return {}; }; leave(SyntaxError); leave(q); leave(SyntaxError); console.log(seen.join());
console.log("end");
