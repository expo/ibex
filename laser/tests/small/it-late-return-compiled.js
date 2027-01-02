// x/s/spread.lsr:34 (`s_q_close`) + x/s/iter.lsr:432 (`close`):
// Compiled for-of loops over plain Array, String, or TypedArray pass the raw object to q_close;
// s_q_close returns early for K_ARR/K_TEXT/K_TA, so a prototype `return` added mid-loop is not called.
const arrProto = Object.getPrototypeOf([].values());
function loopArr(xs, add) {
  let c = 0;
  for (const x of xs) {
    if (add) { arrProto.return = function() { c++; return { done: true }; }; break; }
  }
  if (add) delete arrProto.return;
  return c;
}
loopArr([1, 2, 3], false);
console.log("arr:", loopArr([1, 2, 3], true));
console.log("done");
