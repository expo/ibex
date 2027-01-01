// both (& was): s_list_of (x/s/iter.lsr:1517) and copied (y/s/iter.lsr:865) allocate an output
// list of length `n` BEFORE checking whether an EXTRA array has `cap < n` or holes with getters.
// Spreading a sparse 1-billion-element array whose index 0 getter throws immediately OOM-crashes.
const a = new Array(1000000000);
Object.defineProperty(a, 0, {
  get() {
    throw new Error("stop-at-0");
  },
  configurable: true,
});
try {
  const b = [...a];
  console.log("no-throw", b.length);
} catch (e) {
  console.log("caught:", e.message);
}
console.log("done");
