// x (& was): detaching a TypedArray's ArrayBuffer during a for-of loop or destructuring pattern
// silently ends iteration instead of throwing TypeError (was/s/loop.lsr O_ITFOR/O_ITMORE and was/vm/run.c OP_ITMORE/step_more).
const log = [];
try {
  const ab = new ArrayBuffer(12);
  const ta = new Int32Array(ab);
  ta[0] = 10; ta[1] = 20; ta[2] = 30;
  for (const x of ta) {
    log.push("forof:" + x);
    if (x === 10) ab.transfer();
  }
  log.push("forof-no-throw");
} catch (e) {
  log.push("forof:" + e.name);
}
try {
  const ab2 = new ArrayBuffer(12);
  const ta2 = new Int32Array(ab2);
  ta2[0] = 1; ta2[1] = 2; ta2[2] = 3;
  const obj = { set x(v) { log.push("setx:" + v); ab2.transfer(); } };
  [obj.x, obj.y] = ta2;
  log.push("destr-no-throw:" + obj.y);
} catch (e) {
  log.push("destr:" + e.name);
}
console.log(log.join(","));
console.log("done");
