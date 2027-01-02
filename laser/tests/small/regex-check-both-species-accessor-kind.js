// Turning RegExp[Symbol.species] into a data property holding the native getter keeps the fast path active in both x and was.
const sp = Object.getOwnPropertyDescriptor(RegExp, Symbol.species).get;
Object.defineProperty(RegExp, Symbol.species, { configurable: true, value: sp });
try {
  console.log("ok:", "a,b".split(/,/));
} catch (e) {
  console.log(e.name);
}
