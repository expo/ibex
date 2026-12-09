# Held-Out Kernel Spec 3: `varint_rle` (`LLP 0025` §5.2)

> **Held-out hygiene:** Do **not** mine failures from this spec into `dx-corpus/`.

## Task
Implement a zero-allocation unsigned LEB128 varint encoder/decoder pair over non-negative `i32` values (`0..=2147483647`):

```ts
export function encodeVarints(
  vals: In<Int32Array>,
  count: i32,
  outBytes: Out<Uint8Array>,
  outCap: i32,
): i32

export function decodeVarints(
  bytes: In<Uint8Array>,
  len: i32,
  outVals: Out<Int32Array>,
  outCap: i32,
): i32
```

## Contract
- Certify `"no-alloc"`, `"bounds-eliminated"`, `"no-trap"`, `"terminates"`, `"bit-exact"`.
- `encodeVarints`: returns number of bytes written (`>= 0`), or `-1` if any `vals[i] < 0` or `outCap` is insufficient.
- `decodeVarints`: returns number of values decoded (`>= 0`), or `-1` if the stream is truncated, exceeds 5 bytes (overflow), or exceeds `outCap`.
