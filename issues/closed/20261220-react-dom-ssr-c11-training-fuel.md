# React DOM SSR C11 training spends four fewer fuel units

**Status:** Closed
**Resolution:** C11 uses the VM for computed getters on both first and repeated reads, and preserves operands for a finite-fuel retry. See LLP 0037.000 §49.
**Systems:** AOT, VM, Benchmarks
**Author:** Codex
**Date:** 2026-12-20

The [§40 training executable](../../llp/0037.000-true-bun-style-aot.rfc.md#40-train-the-generated-code)
for React DOM SSR charged **four fewer fuel units** than either the empty
native table or default SSA on macOS arm64. This blocks accepting that
training run for a performance comparison. All 30 answers in every run
matched Node (`ssr=127286 static=273841 tick=25`).

| Runtime option | Empty table | Default SSA | Observed C11 training |
|---|---:|---:|---:|
| Unlimited | 17,502,089 | 17,502,089 | 17,502,085 |
| Unlimited with `--stats` | 17,502,089 | 17,502,089 | 17,502,085 |
| `--fuel 100000000` | 18,063,989 | 18,063,989 | 18,063,989 |
| `--step-fuel 4096` | 18,066,275 | 18,066,275 | 18,066,275 |

All stepped runs paused 4,410 times. The feedback collector itself spent
17,502,089 and reproduced the same profile bytes on a second collection.
The C11 build emitted 120 functions from 122 observed IDs. Default SSA
emitted eight.

## Reproduce

Use the [§39](../../llp/0037.000-true-bun-style-aot.rfc.md#39-remeasure-the-ten-applications)
30-call bundle. The local frozen copy is
`target/bun-aot-0037.006/inputs/react-dom-ssr.mjs`. Its absolute input
path affects bytecode identity. These commands use the original paths
and binaries. Run with no extra Ibex environment switches.

```sh
set -eu
d=/private/tmp/ibex-suite.ydwVpw6B
s=/private/tmp/ibex-ssa-Chjo6qYX/react-dom-ssr.mjs
a=react-dom-ssr
out=$(mktemp -d)
cd "$d"
for k in empty current obs.train
do
  LLVM_PROFILE_FILE="$out/$k.profraw" "./$a.$k" --print-fuel > "$out/$k.out"
  python3 -c 'import json,sys
a,b=[json.load(open(p))[0] for p in sys.argv[1:]]
assert len(a)==30 and a==b' "$a.node" "$out/$k.out"
done
```

To regenerate, use the compiler and training interpreter from
[§§33 and 40](../../llp/0037.000-true-bun-style-aot.rfc.md#33-train-on-resolved-interpreter-calls)
in place of the local tools if needed. Write new artifacts to the
scratch directory above. Repeat the run commands there with
`$d/$a.node` as the reference, or capture `node "$s"` afresh.

```sh
cd "$out"
export IBEX_AOT_RT_LIB="$d/libibex_aot_rt.a"
printf '[]\n' > empty.json
"$d/ibex3c" "$s" -o "$a.ibc"
"$d/ibex3c" "$s" --aot=ssa --aot-select empty.json -o "$a.empty"
"$d/ibex3c" "$s" --aot=ssa --emit-obj "$a.current.o" --aot-report-json \
  -o "$a.current" > "$a.current.json"
"$d/collector" --pgo-feedback "$a.pgo" --print-fuel "$a.ibc"
"$d/newcc" "$s" --aot --aot-report-json --aot-feedback "$a.pgo" \
  --aot-select observed --aot-profile-generate -o "$a.obs.train" > "$a.obs.train.json"
```

### SHA-256 of the measured artifacts

```text
1e89edcaf02e40f35ecd15dc25ba39cf04a1ef896741830d9ed3c54a133a584b  react-dom-ssr.mjs
3613d1b059a3c6117aa60bdaee940f0ede60fc4b11ca659dc8f0454b902af0e9  react-dom-ssr.ibc
89533c4c030eb68e4f871169e711de9ee95f2b62862e1b5235affd681e749fff  react-dom-ssr.pgo
279c90ee24c7f1fc49394a34985bdc068b8da3af00740e23728b42cc76f1d44a  react-dom-ssr.empty
2b98ae8b8988bfefb4fa53761586bde68157bdd11dbb8c0d3e92164161f5e7a9  react-dom-ssr.current
30e4c3c9c69958287ca128561c11e062baa386650163df2f50a1b6f0b2c8152d  react-dom-ssr.obs.train
c5a6ff02215408c44b90a2266128d80027e00047d3bb75b825457a7639369435  ibex3c
eb51b8e09c689614040b0742f4c8a37ecee4a348f6bb22beb0781bec15bac7dc  newcc
a346e671a112b681dc6947027f49de9f6a3a8aef12b369702a5990c4b06cb539  collector
3e4a05d81afaa56aa14bd64f8ee20364a8e82e8a26c6e2a3d75d559e623dda88  libibex_aot_rt.a
```

## Diagnosis and fix

Selecting just the bundled `__accessProp` function reproduced the gap
before the first benchmark call. It also occurred without instrumentation.
The cached C11 path for `this[key]` cancelled the entry charge on every
own getter. Four reads of a dense export slot skipped the VM's tick.
The [setter issue](20261220-prettier-fuel-changes-with-ssa-selection.md)
had a different cause.

[§49](../../llp/0037.000-true-bun-style-aot.rfc.md#49-charge-computed-getters-consistently)
shares the VM's getter decision and preserves the operands on a fuel
pause. The linked regression in `crates/ibex-aot/tests/aot_llp0024.rs`
checks both dynamic and constant keys under unlimited and stepped fuel.
Regenerate the C11 training executable and its profile before comparing
performance. The commands and hashes above describe the original failure.
