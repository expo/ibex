# Stepped RegExp replace retries without progress

**Status:** Closed
**Resolution:** Checked the original control and full Protocols on both hosts. Direct calls keep unspent grants before the first effect, and the matcher charges each completed scan once. See LLP 0037.000 §224.
**Systems:** VM, RegExp, AOT
**Author:** Codex
**Date:** 2026-12-20

On macOS arm64, the normal Protocols build in
[LLP 0037.000 §21](../../llp/0037.000-true-bun-style-aot.rfc.md#21-profile-native-blocks-before-choosing-a-path)
did not complete in 120 seconds with either 4,096 or 65,536 fuel per grant. All 46
main-thread samples during one second were inside `string_replace_regexp`.
The ordinary run finishes in about 1.3 seconds. With 1,048,576 fuel
per grant the application finishes with 60 pauses.

A small control reproduces the stall with **no native guest entries**.
Use a process timeout for the last command.

```sh
printf '[]\n' > vm-only.json
cat > repeat.js <<'JS'
const input = "a".repeat(8000);
console.log(input.replace(/a/g, "b").length);
JS
ibex3c --script repeat.js --aot=ssa --aot-select vm-only.json -o repeat
./repeat --print-fuel
./repeat --print-fuel --step-fuel 1048576
./repeat --print-fuel --step-fuel 4096
```

Both completing runs printed 8000 and consumed 8,000 units. The last
run produced no answer within a two-second cutoff. The full Protocols
case and this control use the same production runtime archive.

[The RegExp helper](../../crates/ibex-vm/src/regexp_js.rs#L222) supplies
the remaining fuel to the global search and discards partial results
on budget exhaustion. [The standalone runner](../../crates/ibex-vm/src/aot_rt.rs#L511)
keeps granting the same slice. Check whether the resumed call restarts
the same search on every grant. Preserve the hard budget and avoid
replaying replacement callbacks or observable property accesses. Test
that a stepped host can either make progress or detect that this
operation requires a larger grant.
