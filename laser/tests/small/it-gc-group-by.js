// File 2: y-gc-group-by.js (`y/vm/lib_object.c:184` `group_to` missing KEEP(k) during key_of(k))
function pad() {
  const r = [];
  for (let i = 0; i < 16; i++) r.push({ a: i, b: i + 1, c: i + 2, d: i + 3 });
  return r.length;
}
function test() {
  function* gen() {
    for (let i = 0; i < 5; i++) yield i;
  }
  const obj = Object.groupBy(gen(), (x) => {
    pad();
    const k = {
      tag: "g_" + x,
      get [Symbol.toPrimitive]() { pad(); return undefined; },
      toString() { return this.tag; }
    };
    pad();
    return k;
  });
  console.log("groupBy:", obj.g_0[0], obj.g_4[0]);
}
test();
console.log("done");
