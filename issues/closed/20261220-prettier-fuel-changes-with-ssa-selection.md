# Prettier fuel changes with SSA selection on short and stepped runs

**Status:** Closed
**Resolution:** Route cacheable named setter fills and hits through one resumable call. Stock SSA and C11 agree on Prettier output, entry fuel, pauses and hard cutoffs in LLP 0037.000 §36.
**Systems:** AOT, SSA, VM
**Author:** Codex
**Date:** 2026-12-20

[Verified fix and updated fuel totals](../../llp/0037.000-true-bun-style-aot.rfc.md#36-charge-every-cacheable-named-setter-on-entry). The reproduction and figures below describe the affected build.

The same Prettier bytecode returns every expected answer but charges
different fuel depending on which functions have native bodies. This
reproduces after the [earlier constructor fix](20261220-selecting-a-bound-target-or-base.md).
The original unlimited 30-batch workload still passes.

On macOS arm64 take `prettier-format-js.mjs` from
[the app experiment](../../llp/0037.007-native-coverage-experiment.research.md#7-reproduction).
Its SHA-256 begins `025d27d91b8929a5`. Change only the loop bound.

```sh
sed 's/__i<30/__i<2/' prettier-format-js.mjs > short.mjs
printf '[]\n' > vm.json
printf '["fn#15"]\n' > single.json
for pick in vm.json single.json all; do
  ibex3c short.mjs --aot=ssa --aot-select "$pick" -o "short.$pick"
  "./short.$pick" --print-fuel
  "./short.$pick" --print-fuel --step-fuel 4096
done
```

| Work | Empty / default | Only #15 | All eligible |
|---|---:|---:|---:|
| Two batches | 4,856,825 | 4,856,830 | 4,856,830 |
| Two with 4,096 per grant | 4,901,959 | 4,901,972 | 4,901,972 |
| Thirty batches | 72,815,882 | 72,815,882 | 72,815,882 |
| Thirty with 4,096 per grant | 73,493,388 | 73,493,388 | 73,493,389 |

The short bytecode SHA-256 is
`8bc10ab9d09ad6e9a3bdd12eba3c057f0f823abea19e8bad202cef60494caa6a`.
All stepped cases paused 1,196 or 17,942 times respectively. The short
test also differs with every eligible body except #15. Selecting the
rest-argument arrow inside `Q` alone is sufficient for a reproducer.

## Five setter calls explain the unstepped difference

Tracing dispatch on the short bytecode with empty and #15-only selection
found five parser stores where the VM filled a setter cache and #15-only
hit it. Each hit spent one additional unit. The first store began at
2,589,116 units in both runs.

| Caller function and bytecode PC | Setter | Hits gained |
|---|---|---:|
| #907 at 249 | #955 `canStartJSXElement` | 1 |
| #1028 at 13 | #957 `containsEsc` | 1 |
| #1163 at 41, #1159 at 134, #1172 at 127 | #935 `canStartArrow` | 3 |

On a hit, [`L_call_setter_slow`](../../crates/ibex-vm/src/dispatch.c#L1172)
pushes a guest frame and charges entry. On a fill, [`object_put.rs`](../../crates/ibex-vm/src/object_put.rs#L147)
records the setter and [`set_accessor`](../../crates/ibex-vm/src/descriptor.rs#L110)
calls `vm.call_value` without that tick. Disabling only `forward_rest`
raised the VM total to 4,856,830. The charges occur outside #15.

With 4,096-unit grants the same first store diverged at 2,607,180,
before pause 637. Forcing all setter hits through ordinary assignment in
a diagnostic build equalized the two short runs at 4,837,572 unstepped
and 4,882,703 stepped (1,192 pauses). This control removes entry charges
and changes pause points. The repaired stock SSA builds also resolve the stepped differences,
including the 30-batch +1. See the verification linked at the top.

## Small VM control

```js
class A { set x(v) { this.y = v } }
const a = new A(); a.y = 0;
function put(a, v, same) { if (same) a.x = v; else a.x = v; }
put(a, 1, true); put(a, 2, true); print(a.y);
```

Preinitializing `y` keeps the shape stable. Change only the second
`true` to `false` to use a fresh store site. Both print 2. Empty and
all-eligible SSA each spend 4 units for the repeated site and 3 for the
fresh site, with 4 and 3 pauses under `--step-fuel 1`. With empty
selection and `--fuel 4`, the repeated site exhausts the budget and
the fresh site finishes.

## Fix and verification

Follow the [getter cache fill precedent in LLP 0032.003 §2.1](../../llp/0032.003-method-getter-inlining-loop-precision-and-osr.rfc.md#L340).
Resolve a cacheable own or inherited JS setter once and enter it through
the same resumable call path on a fill and a hit. If the entry tick
uses the last unit, pause before the setter body with its receiver,
argument and caller's post-store continuation intact. Resume without
repeating lookup, charging again or replaying the store. See
[LLP 0001 §8](../../llp/0001-ibex3-vm-architecture.rfc.md#8-deterministic-resumable-fuel-cratesibex-vmsrcfuelrs)
and [LLP 0004 on cached setters](../../llp/0004-aot-native-compilation.rfc.md#cached-setter-calls).
Recheck answers, pauses and exact fuel across selections in all four
rows. Original run logs and pause traces are under
`target/bun-aot-0037.007/{checknew.log,ssacontrol/}`.

## A hard limit makes this observable on both backends

With the frozen, unmodified compiler and runtime from
[LLP 0037.007 §7](../../llp/0037.007-native-coverage-experiment.research.md#7-reproduction),
reuse the two-batch source and selections above. Keep lockdown on.
The short bytecode digest above matches all four builds.

```sh
for backend in --aot=ssa --aot; do
  for pick in vm.json single.json; do
    ibex3c short.mjs "$backend" --aot-select "$pick" -o short
    ./short --print-fuel --fuel 4901946
  done
done
```

Both empty tables finish with the two Node answers. Both #15-only
tables exit 1 with empty stdout and a budget error. Binary search
found the minimum completing grants at 4,901,946 and 4,901,951
respectively. An explicit finite budget changes the accounting.
Use the actual boundary for this test, not the unlimited total.

The [five-batch transfer test](../../llp/0037.010-runtime-and-transfer.research.md#the-fuel-failure)
also fails at a hard limit. Include C11 and finite exit status when
checking the fix. Local evidence and the binary search are in
`target/bun-aot-0037.010/transfer/single/`.

Changing only the heap ceiling on the same two-batch empty-table
binary also changes the total. With `--stats --print-fuel`, compare
`--max-heap-mb 16` (4,856,825), 24 (4,856,830), and 32 (4,856,825).
At 64 MiB the empty and #15-only tables have seven minor collections
apiece but different totals. With the rest forwarding shortcut still
active, allocating and discarding its ordinarily omitted array moves
the empty-table total by five. See the controlled relinks and heap
sweep in [LLP 0037.010](../../llp/0037.010-runtime-and-transfer.research.md#the-fuel-failure).
