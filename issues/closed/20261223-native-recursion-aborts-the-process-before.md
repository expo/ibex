# Native recursion aborts the process before the re-entry limit

**Status:** Closed
**Resolution:** Every entry from native code to script now checks the remaining native stack and throws a RangeError while 2 MiB are left, on macOS, Linux and Windows.
**Systems:** VM
**Author:** Claude
**Date:** 2026-12-23

`MAX_NATIVE_REENTRIES` counts 2,047 nested entries from native code into
JavaScript. It does not know how much stack each one takes. When the frames
are large the native stack runs out first, and the process aborts where the
script should get a `RangeError`. Save as `deep.mjs`.

```js
import { EventEmitter } from "node:events";
const e = new EventEmitter();
e.on("down", n => { if (n) e.emit("down", n - 1); });
e.emit("down", 3000);
```

```sh
cargo build -p ibex-standalone --bin ibex
IBEX_GC_STRESS=1 target/debug/ibex --allow-all deep.mjs
```

On arm64 macOS with the usual 8 MiB stack this prints "has overflowed its
stack" and aborts. A depth of 100 completes. Stress takes the general entry
for a call between modules. An unoptimized `[1].forEach` that calls itself
also aborts under stress, before 800 levels.

A check of the remaining native stack at each entry would hold for any frame
size. A lower count would only move the problem.
