# Array.from restarts without progress on small fuel grants

**Status:** Closed
**Resolution:** Charge Array.from inside the bounded traversal scope. Preserve the mapper prefix, iterator close and one-shot refusal on short grants.
**Systems:** VM, Arrays, Fuel
**Author:** Claude Code
**Date:** 2026-12-22
**Related:** LLP 0031.017

A program that resumes with fewer than 1,024 fuel units never finishes this call.

```sh
echo "const a = Array.from({length: 1024}, (_, i) => i); console.log(a.length)" > from.js
ibex3c --script from.js --aot -o from
./from --print-fuel --step-fuel 4096   # 1024, fuel_spent=1024
./from --print-fuel --step-fuel 31     # no output, runs until killed
```

`Array.prototype.sort` had the same fault. It was fixed by adding it to the scoped traversals in `call_builtin` (`crates/ibex-vm/src/builtins.rs`). Check whether `ArrayFrom` can join that list: it also reads an iterator and calls a map function. Replaying the call can repeat both.
