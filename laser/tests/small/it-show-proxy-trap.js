// x/vm/lib_console.c:256 (`show`):
// Formatting an error message for an invalid Proxy receiver calls maker_of(proxy),
// observably invoking the Proxy's getPrototypeOf trap. (Same in `was`; fixed in `y`.)
let trapped = 0;
const p = new Proxy({}, {
  getPrototypeOf(t) { trapped++; return Reflect.getPrototypeOf(t); }
});
try {
  Object.getPrototypeOf([].values().map(x => x)).next.call(p);
} catch (e) {}
console.log("trapped:", trapped);
console.log("done");
