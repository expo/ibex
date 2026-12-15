# AOT charges 2 fuel units less than the interpreter for f.call(this) on a method read from the prototype

**Status:** Closed
**Resolution:** The Rust fallback for .call and bound functions now charges the same call tick as the C forwarders
**Systems:** AOT, VM
**Author:** Krzysztof Magiera
**Date:** 2026-12-13

Found while writing `aot_pic_proto_overflow_method_and_header_reload_after_add`
(`crates/ibex-aot/tests/aot_pic_cse_fastpaths.rs`). With the last line of `Tree.prototype.insert`
written as

```js
const f = this.m11;
return f.call(this) + this.size + (this.root.left === null ? 0 : this.root.left.k);
```

`verify_aot_parity` fails with `AOT UBSan fuel mismatch` (interpreter 1200, AOT 1198); output
matches. The mismatch is the same at `6d581cf` (before round 31), so it does not come from the
inline prototype-overflow read or the header reload. The committed test calls `f()` instead.
