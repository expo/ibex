// x (& was): s_q_step, next_val_slow, it_next_ dispatch `I_FGENNEXT` on any `G_GEN` without
// checking `(gs.kind & S_ASYNC) == 0`, running an async generator synchronously instead of throwing TypeError.
async function* ag() {
  yield 1;
  yield 2;
}
const genNext = Object.getPrototypeOf((function* () {})()).next;
const a = ag();
a.next = genNext;
a[Symbol.iterator] = function () { return this; };
try {
  for (const x of a) console.log("got:", x);
  console.log("no-throw");
} catch (e) {
  console.log("threw:", e.name);
}
console.log("done");
