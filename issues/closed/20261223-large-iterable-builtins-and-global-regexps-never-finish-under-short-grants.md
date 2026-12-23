# Large iterable builtins and global RegExps never finish under short grants

**Status:** Closed
**Resolution:** Preserve iterable effects in a bounded traversal and distinguish resolved RegExp retries from observable method lookups.
**Systems:** VM, AOT, Fuel
**Author:** Claude Code
**Date:** 2026-12-23

With `--step-fuel`, some calls restart from the beginning each time a
grant runs out. If one call costs more than the grant, the program
never finishes. Both cases below behave the same before and after #136.

**Iterables of 1,024 or more entries.** These time out at grants of 7
and 503. At 1,500 they finish, but charge 2,524 fuel. Without stepping,
`Object.fromEntries` charges 2,312.

```js
const e = [];
for (let i = 0; i < 1289; i++) e.push(["p" + i, i]);
Object.fromEntries(e); // also new Map(e) and new Set(e)
```

**Global RegExps with several matches.** This costs 27 fuel, times out
at grants of 1 to 25 and finishes at 30. `match` and a callback
replacement do the same.

```js
"aab,abc ,x1 22-33 bcd".replace(/^a|c$/gm, "z");
```

The RegExp example requires a mutable realm. With default lockdown
the original example already completed at grants of one tick in #136.
Use `--no-lockdown` on the compiled program to reproduce the stall.

Compile with `ibex3c file.js --script --aot -o out`, then run
`./out --print-fuel --step-fuel 7`.

[LLP 0031.017](../../llp/0031.017-stepped-array-traversals.rfc.md) fixed
the same problem for `Array.from` by keeping the call inside the scoped
traversal charge. Check whether that suits `Object.fromEntries`. The
collection constructors take a different path. For each, test that
getters, iterator steps and iterator closing are not repeated, and that
hard limits still stop the program.
