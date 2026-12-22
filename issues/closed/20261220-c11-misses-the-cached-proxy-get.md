# C11 misses the cached Proxy get entry charge

**Status:** Closed
**Resolution:** Share cached get-trap frame preparation, verify replacement closures before entry and charge the child once in C11.
**Systems:** AOT, VM, Fuel
**Author:** Codex
**Date:** 2026-12-20

With the same bytecode and ordinary collection, a hard fuel grant of
three stops the empty native table in a Proxy's second `get` trap.
Broad C11 instead prints `84` and exits successfully. This also reproduces
without guest feedback or Clang profile use. Treat C11 variants that fail
this comparison as ineligible for selection.

## Reproduce

Observed on macOS arm64 at `00375df5` with the 2026-12-20 working tree.
Save as `key.mjs` and use an `ibex3c` and AOT runtime built together.

```js
const p=new Proxy({x:42},{get(o,k){return o[k]}});
function read(p,k) {return p[k]+p[k]}
console.log(read(p,'x'));
```

```sh
printf '[]\n' >empty.json
ibex3c key.mjs --aot=ssa --aot-select empty.json -o empty
ibex3c key.mjs --aot -o broad
for bin in empty broad; do
  "./$bin" --print-fuel
  "./$bin" --print-fuel --fuel 3 || echo "exit $?"
  "./$bin" --print-fuel --step-fuel 3
done
```

| Options | Empty table | C11 |
|---|---|---|
| Unlimited | 84, fuel 3 | 84, fuel 2 |
| `--fuel 3` | Exit 1, no stdout | Exit 0, 84 |
| `--step-fuel 3` | One pause, fuel 3 | Zero pauses, fuel 2 |

At grant two both runs pause once and spend three. Checking only one
small grant misses the bug. Named reads also reproduce with `p.x+p.x`.

## Cause and repair

The first access reaches Rust's `proxy_get` and records the handler
shape. On the second access `L_call_proxy_get_slow` in
`crates/ibex-vm/src/dispatch.c` can push the trap's frame and charge
one entry tick. The C11 slow helpers in `dispatch_compact.inc.c`
always take the synchronous route for a Proxy. It omits that tick.

[LLP 0037.000 §43](../../llp/0037.000-true-bun-style-aot.rfc.md#43-enter-a-cached-proxy-get-trap-once) shares the dispatcher's guarded frame preparation with
`ibex_aot_compact_get_id_slow` and `ibex_aot_get_by_val_slow`. Use
`aot_enter_compact_frame` for a prepared frame. Keep the materialized
module-string check for named reads, the depth and stack checks and
the existing fallback on a miss. When `handler.get` changes without
changing its shape, the replacement can still need verification in the
VM while its compiled copy already has code. Verify it at the original
instruction before frame publication. Propagate a verification failure
without retrying the lookup.

An isolated prototype matched 216 paired VM/C11 checks across six
witnesses and 80 more with GC stress. A private Rust regression also
checked a replacement trap against the VM, an empty table and C11
at hard grants one through four. The first fill still runs
synchronously. The separate [numeric key GC issue](../20261212-proxy-index-reads-change-fuel-under.md)
remains open. The shared arm64 release build passed the reproducer with hard grants
three and four and a stepped grant of three. Both backends now pause
once at that step and spend three units. The local evidence and candidate patch are in the Git-ignored
`target/bun-aot-0037-proxy-get-fuel/`.
