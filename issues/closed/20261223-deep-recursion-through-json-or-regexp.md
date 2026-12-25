# Deep recursion through JSON or RegExp aborts ibex3

**Status:** Closed
**Resolution:** The VM now tests the native stack itself on every entry from native code to script, including the C callback loops, so every host gets the RangeError. crates/ibex-vm/tests/native_stack.rs covers 1 MiB and 16 MiB stacks.
**Systems:** VM
**Author:** Claude
**Date:** 2026-12-23

`ibex` throws a `RangeError` while 2 MiB of native stack are left, because it
gives the VM a check in `spread_stack_available`. `ibex3` and compiled
programs do not. They only have the limit of 2,047 nested entries, and some
builtins use more than 4 KiB for each. Save as `deep.mjs`.

```js
function f(n) { return JSON.stringify({ toJSON() { return f(n + 1); } }); }
try { f(1); } catch (e) { console.log(e.name); }
```

```sh
ibex3c deep.mjs -o deep.ibc
ibex3 deep.ibc
```

On x86-64 Linux with the usual 8 MiB stack this prints "has overflowed its
stack" and aborts. With a stack of 64 MiB it prints `RangeError`. A `toJSON`
method, a getter read by `JSON.stringify`, a replacer, a reviver and
`RegExp.prototype[Symbol.replace]` with a `flags` getter abort. 41 other ways
to call back into script do not.

Compiled functions stop at 256 nested calls, before the stack runs out. A
compiled program aborts only when the recursion stays in interpreted code.

The check could move into the VM, or these two hosts could install it too.
