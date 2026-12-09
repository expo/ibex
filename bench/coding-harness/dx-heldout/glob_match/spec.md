# Held-Out Kernel Spec 2: `glob_match` (`LLP 0025` §5.2)

> **Held-out hygiene:** Do **not** mine failures from this spec into `dx-corpus/`.

## Task
Implement a zero-allocation ASCII path glob matcher exporting:

```ts
export function matchGlob(
  pat: In<Uint8Array>,
  patLen: i32,
  text: In<Uint8Array>,
  textLen: i32,
): i32
```

## Contract
- Certify `"no-alloc"`, `"bounds-eliminated"`, `"no-trap"`, `"terminates"`, `"bit-exact"`.
- Return `1` if `text[0..textLen)` matches `pat[0..patLen)`, else `0`.
- Wildcard semantics:
  - `?` matches any single byte except `/` (`47`).
  - `*` matches zero or more bytes except `/` (`47`).
  - `**` matches zero or more bytes including `/` (`47`).
  - All other bytes match literally.
- Must run in polynomial worst-case time (no exponential backtracking) with O(1) extra memory.
