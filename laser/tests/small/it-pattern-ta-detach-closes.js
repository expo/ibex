// y/vm/run.c:671 (`step_more`):
// When a TypedArray is detached mid-destructuring, `step_more` throws TypeError without clearing `*t = REF(EMPTY)`,
// so the pattern unwind handler erroneously calls ArrayIteratorPrototype.return().
// (`x` passes in all four modes; `was` silently finishes without throwing on detached TA.)
const arrProto = Object.getPrototypeOf([].values());
const ta = new Uint8Array(new ArrayBuffer(3));
ta[0] = 1; ta[1] = 2; ta[2] = 3;
let closed = 0;
const target = {
  set x(v) {
    ta.buffer.transfer();
    arrProto.return = function() { closed++; return { done: true }; };
  }
};
try {
  let b;
  [target.x, b] = ta;
} catch (e) {
  console.log("ta-detach-throw:", e.name, "closed:", closed);
}
delete arrProto.return;
console.log("done");
