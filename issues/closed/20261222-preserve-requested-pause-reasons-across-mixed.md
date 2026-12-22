# Preserve requested pause reasons across mixed AOT frames

**Status:** Closed
**Resolution:** At refill, recognize guest return links across dispatcher boundaries and defer a pause through synchronous holders. All four registration modes preserve Interrupt and the original cursor at 290 ticks on both hosts.
**Systems:** VM, AOT, Fuel
**Author:** Codex
**Date:** 2026-12-22

On `4101e7de`, request a pause synchronously from a `ProfilerSink` on
`JsBoundaryKind::SliceRefill` when fuel spent reaches the initial grant
of 290. Register all compiled functions, omit only `erase` or omit only
`scan` in separate runs. Use an `InterruptHandle` and inspect
`last_pause_reason()` after `run_loaded_module_stepped`.

```js
(function() {
  function erase(next, i) {
    for (;;) {
      const n = next[i];
      if (n < 0) return i;
      if (n > 511) throw i;
      next[i] = -1;
      i = n;
    }
  }
  function other(next,i) {return i+7;}
  function scan(next, other) {
    let sum = 0;
    for (let i=0; i<288; ++i) {
      sum += erase(next,i);
    }
    return other ? sum : -1;
  }
  const next = new Int32Array(288);
  for (let i=0; i<287; ++i) next[i] = i+1;
  next[287] = -1;
  console.log(scan(next, other),next.join());
})();
```

The interpreter alone and complete registration report `Interrupt`.
Either mixed table reports `OutOfFuel`. All four runs agree on the
paused PC in `erase`, the cursor at 1, the first committed write,
the final output and 1,150 fuel after resuming. The caller optimization
retains this behavior. Check whether crossing the mixed boundary
overwrites the original reason. Test the reported reason as well as
the saved frame and the abort path.
