# Calls that still never finish under short grants

**Status:** Open
**Systems:** VM, AOT, Fuel
**Author:** Claude Code
**Date:** 2026-12-23

These calls restart when a grant runs out. If one call costs more than a
grant, the program never finishes.

## Array flat and concat

`flat` charges 1,024 fuel for each 1,024 items. This times out at `--step-fuel` 1, 7, 100 and 503:

```js
const rows = [];
for (let i = 0; i < 1500; i++) rows.push([i]);
console.log(rows.flat().length);
```

`concat` stalls the same way. `[].concat(a, a)` with three million items
in `a` times out at a grant of five million.

[LLP 0031.017](../llp/0031.017-stepped-array-traversals.rfc.md) keeps
similar calls inside one bounded traversal. That does not suit these two:
the overdraw cap is 65,536, and larger copies that finish today would be
refused. Consider saving progress between grants, or using the bounded
traversal only when the full cost is known to fit under the cap.

A retry also repeats any getters on array-like arguments to `concat`.

## RegExps that need backtracking

A single `test`, `exec`, `search` or `split` restarts its matcher. Compile
these with `--script --aot` and run them with `--no-lockdown`:

```js
/(a|ab)(c|bcd)/.test("a".repeat(900)); // times out at 7 and 503
"x".repeat(900).search(/(a|ab)(c|bcd)/); // times out at 7
"aab,abc ".repeat(40).split(/a+(b)?/); // times out at 7 and 503
```

Taking one item from such an iterator does the same, for example in
`const [, ...rest] = text.matchAll(/b+(c)?/g)` at a grant of 7.

`replace`, `replaceAll` and `match` with the same kind of pattern finish.
