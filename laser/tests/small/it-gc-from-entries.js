// Test y/vm/lib_object.c:165 (`entry_to`) fast path (`entry_of`) missing KEEP(k) AND `y/vm/lib_object.c:184` (`group_to`) missing KEEP(k) AND `y/vm/lib_array.c:86` (`from_one`) missing KEEP(x)
// Split into 3 separate minimal tests so we see each one individually against x, y, and was!
// File 1: y-gc-from-entries.js
function pad() {
  const r = [];
  for (let i = 0; i < 16; i++) r.push({ a: i, b: i + 1, c: i + 2, d: i + 3 });
  return r.length;
}
function test() {
  let cur = null;
  function makeEntry(idx) {
    pad();
    const k = {
      tag: "key_" + idx,
      get [Symbol.toPrimitive]() {
        cur[0] = null;
        pad();
        return undefined;
      },
      toString() { return this.tag; }
    };
    pad();
    const v = { val: idx * 10 };
    pad();
    cur = [k, v];
    return cur;
  }
  function* gen() {
    for (let i = 0; i < 5; i++) yield makeEntry(i);
  }
  const obj = Object.fromEntries(gen());
  console.log("fromEntries:", obj.key_0.val, obj.key_4.val);
}
test();
console.log("done");
