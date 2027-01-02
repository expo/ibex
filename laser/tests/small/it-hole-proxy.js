// hole of an array, whose prototype is a proxy with a getter for its trap that uses up the iterator
let junk = [], n = 0, it;
function make() {
  const a = [, , "x"];
  Object.setPrototypeOf(a, new Proxy(Array.prototype, { get get() { if (it) { const i = it; it = null; while (!i.next().done); for (let k = 0; k < 100; k++) junk[k] = [k, { k }]; } return (t, k, r) => { n++; return Array.isArray(r) ? r.length + ":" + r[2] : Reflect.get(t, k, r); }; } }));
  return Array.prototype.values.call(a);
}
it = make(); const i2 = it;
console.log(i2.next().value, i2.next().done, n > 0); console.log("end");
