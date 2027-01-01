// y/vm/object.c:137 (`extras`):
// Compact built-in iterators (Map/Set/Array/String) cannot acquire own properties in `y` (and `was`),
// exiting with "not supported: setting a property on this kind of object". (`x` supports this via s_iterator_props.)
const m = new Map([["a", 1], ["b", 2]]);
const it = m.entries();
const out = [];
for (const [k, v] of it) {
  out.push(k + ":" + v);
  if (k === "a") it.extra = 42;
}
console.log("map-it-props:", out.join(","), it.extra);
console.log("done");
