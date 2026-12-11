# Interpreter misses the enclosing try for an exception from a cached accessor

**Status:** Open
**Systems:** ibex-vm
**Author:** Claude
**Date:** 2026-12-11

The interpreter does not find the enclosing handler when a getter or setter throws from a site whose accessor is already cached. The first throw is caught, the second one escapes the function. AOT code catches both.

```js
const traps = { get g() { throw new Error("getter"); } };
function t() {
  for (let i = 0; i < 3; i++) {
    try { traps.g; } catch (e) { console.log("caught", i); }
  }
}
t();
```

Expected `caught 0`, `caught 1`, `caught 2`. `ibex3` prints `caught 0` and exits with the uncaught error. `aot_shared_exits_keep_throw_pc_stack_fuel_and_gc` in `crates/ibex-aot/tests/aot_pic_cse_fastpaths.rs` spells out the AOT result because of this; switch it to `verify_aot_parity` when fixing.
