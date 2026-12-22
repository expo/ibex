# Stepped RegExp split times out with a custom constructor getter

**Status:** Closed
**Resolution:** Keep the species lookup and search inside one bounded stepped call. Both C11 and the empty SSA selection now read constructor once and spend 23 ticks with a one-tick grant.
**Systems:** VM, RegExp, fuel
**Author:** Codex
**Date:** 2026-12-21

On macOS arm64, pausing during a single `String.prototype.split` can
replay an observable read of the separator's `constructor`. An empty SSA
table reproduces this in the VM. The second read below throws so the
failure is easy to see without waiting for a timeout.

```sh
printf '[]\n' > vm-only.json
cat > probe.js <<'JS'
let calls = 0;
const x = /[ ]+/;
Object.defineProperty(x, "constructor", {
  get() {
    if (++calls === 2) throw Error("constructor repeated");
    return RegExp;
  }
});
console.log("a b c d e f g h i j k".split(x).length, calls);
JS
node probe.js
ibex3c --script probe.js --aot=ssa --aot-select vm-only.json -o probe
./probe --no-lockdown --print-fuel
./probe --no-lockdown --print-fuel --step-fuel 512
./probe --no-lockdown --print-fuel --step-fuel 5
```

Node and both completing Ibex runs print `11 1`. Ibex consumes 23 fuel.
Grants of 1, 5 and 7 each produce `pauses=1` and exit 1 with
`Error: constructor repeated`. Replacing the throwing line with
`calls++;` and rebuilding makes all three small grants time out with
no output under a one-second process limit.

Investigate recovery in `builtin_regexp_symbol_split` for custom species
lookup. Preserve the single constructor read and progress across pauses,
including exact charging and hard fuel exhaustion. This receiver takes
the general path. The plain RegExp fast split accounting change leaves
the timeout reproducible.

See also [stepped RegExp replace](../20261220-stepped-regexp-replace-retries-without-progress.md),
a separate operation with a similar progress symptom.
