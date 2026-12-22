# Selecting a bound target or base constructor for SSA changes fuel

**Status:** Closed
**Resolution:** Cold forwarded targets now verify before guest entry. Relinking the original objects against runtime d3d05ec9 restored equal fuel across five apps.
**Systems:** AOT, VM
**Author:** Codex
**Date:** 2026-12-20
**Related:** LLP 0037.005

In the affected builds compiling only `X` adds one fuel unit on the first forwarded call. Save
either example by itself as `case.mjs` in a scratch directory.

```js
function X(v) { return v }
const Y = X.bind(null)
for (let i = 0; i < 1; i++) console.log(Y(i))
```

```js
class X { constructor(v) { this.v = v } }
class Y extends X {}
for (let i = 0; i < 1; i++) console.log(new Y(i).v)
```

```sh
echo '["X"]' > only-x.json
ibex3c case.mjs --aot=ssa -o auto
ibex3c case.mjs --aot=ssa --aot-select only-x.json -o selected
./auto --print-fuel
./selected --print-fuel
```

Both print 0. The bound case charges 2 versus 3 and the constructor
charges 3 versus 4. With three iterations the totals are 6 versus 7 and
9 versus 10. Using `--aot-select all` agrees with selecting X. Executing
`new X(42)` before the loop eliminates the difference in both examples.
Reproduced on macOS arm64 with two working builds over `00375df5`
(compiler hashes `e56f512c` and `b74b52d4` for the one-iteration cases).

Cold bound and super calls could miss the guest entry charge when the
target had no code pointer yet. The concurrent change to
[dispatch.c](../../crates/ibex-vm/src/dispatch.c) calls
[verify_forward_entry](../../crates/ibex-vm/src/dispatch_direct.h#L37-L47)
before preparing that frame. The [forwarding tests](../../crates/ibex-vm/src/fuel_tests/forwarded.rs)
compare lazy and eager verification, effects, fuel and pause stacks.
In a fresh runtime build the small cases charged 3 and 4 respectively
under all four selections, including an empty list.

In the frozen [LLP 0037.005](../../llp/0037.005-ordinary-javascript-costs.research.md)
30-call apps I split the all-selection manifest and tested each suspect
individually on four-call copies. I then matched by name, source line
and bytecode length and tested both sets on the unmodified originals.

| App | Select only these original function IDs | Fuel with only these, also with all | Fuel excluding these, also default |
|---|---|---:|---:|
| Prettier | 261, 976, 1685, 2796, 2808, 2827, 2829, 2840, 2844, 2845, 2846, 2847 | 72,815,882 | 72,815,870 |
| GraphQL | 253, 254, 303, 930, 1027 | 29,744,978 | 29,744,973 |
| PostCSS | 34, 402 | 14,004,902 | 14,004,900 |

The 12 Prettier functions are constructors. GraphQL has three bound
targets and two base constructors. PostCSS has Stringifier and Container.
All 180 original checks passed across the six subset and complement runs.
Function IDs are local to these bundles. Use the small fixtures for regression tests.

After relinking the original default and all-selection objects with
runtime `d3d05ec9`, all 300 app checks passed across five pairs. Both modes
charged 72,815,882 on Prettier, 29,744,978 on GraphQL and 14,004,903 on
PostCSS. Protocols and React DOM SSR still matched at 61,889,904 and 17,502,089.
