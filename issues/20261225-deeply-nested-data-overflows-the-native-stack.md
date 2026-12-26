# Deeply nested data overflows the native stack

**Status:** Open
**Systems:** VM
**Author:** Claude
**Date:** 2026-12-25

Recursion that calls back into script throws a `RangeError` before the native
stack runs out. These builtins recurse over a value without entering script,
so they never reach that check, and the process aborts.

With an 8 MiB stack on x86-64 Linux, these abort in a release `ibex3`:

- `flat(Infinity)` on 200,000 nested arrays
- a regular expression with 20,000 nested lookaheads. Node aborts here too.

With 1 MiB, `String` of 200,000 nested arrays and a regular expression with
50,000 nested groups abort as well. With 8 MiB they throw.

`crate::native_stack::low` gives the answer to test in each recursion.

## Proxies (fixed 2026-12-26)

Long chains of proxies, and prototype cycles through a proxy, also aborted the process or never
returned. Now every proxy operation checks the stack first, and the cycle check of
`Object.setPrototypeOf` stops at a proxy. `proxy_recursion_throws_instead_of_overflowing_the_stack`
covers both. `instanceof` and `isPrototypeOf` on such a cycle still return `false`, where Node
throws a `RangeError`.
