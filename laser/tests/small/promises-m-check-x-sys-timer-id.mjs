// __sys.timer (used by Node modules) invokes __sys.timerTo callback with the timer's numeric id,
// but x/s/jobs.lsr:122 leaves `x` as UNDEFINED instead of `bits(f64(id))`, so x/s/promises.lsr:751 calls timerTo(undefined)!
if (globalThis.__sys) {
  let got = "none";
  __sys.timerTo((id) => { got = String(typeof id) + " " + (id === want); });
  const want = __sys.timer(1, false);
  setTimeout(() => console.log("sys timer:", got), 30);
} else {
  console.log("sys timer: number true");
}
