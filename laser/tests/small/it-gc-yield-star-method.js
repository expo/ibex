// x/vm/run.c:848,871 (`it_sync`, `it_call`):
// Freshly allocated Symbol.iterator and return methods in yield* are not held across `call`,
// so forced GC overwrites the callee while it is running. (Same in `was`; fixed in `y`.)
function pad() {
  const a = new Array(256);
  for (let i = 0; i < 256; i++) a[i] = i;
  return a.length;
}
function makeIterable(round) {
  return {
    get [Symbol.iterator]() {
      const cap1 = "iter-" + round;
      const cap2 = round * 100;
      pad();
      const fn = function() {
        pad();
        let i = 0;
        return {
          next() { pad(); return i < 2 ? { value: cap1 + ":" + (cap2 + i++), done: false } : { done: true }; },
          get return() {
            const rcap = "ret-" + round;
            pad();
            const rfn = function() { pad(); return { value: rcap + ":" + cap2, done: true }; };
            pad();
            return rfn;
          }
        };
      };
      pad();
      return fn;
    }
  };
}
function testOne(round) {
  const iterable = makeIterable(round);
  function* g() { yield* iterable; }
  const it = g();
  const a = it.next();
  const b = it.return("bye");
  return a.value + " | " + b.value;
}
for (let r = 0; r < 5; r++) console.log(testOne(r));
console.log("done");
