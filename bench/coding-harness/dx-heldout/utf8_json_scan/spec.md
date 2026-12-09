# Held-Out Kernel Spec 1: `utf8_json_scan` (`LLP 0025` §5.2)

> **Held-out hygiene:** Do **not** mine failures from this spec into `dx-corpus/`.

## Task
Implement a zero-allocation UTF-8 JSON structural token scanner exporting:

```ts
export function scanJsonTokens(
  buf: In<Uint8Array>,
  len: i32,
  outKinds: Out<Int32Array>,
  outStarts: Out<Int32Array>,
  outLens: Out<Int32Array>,
  outCap: i32,
): i32
```

## Contract
- Certify `"no-alloc"`, `"bounds-eliminated"`, `"no-trap"`, `"terminates"`, `"bit-exact"`.
- Skip ASCII whitespace (`0x20`, `0x09`, `0x0a`, `0x0d`).
- Emit token kind codes:
  - `1`: `{`, `2`: `}`, `3`: `[`, `4`: `]`, `5`: `:`, `6`: `,` (each length 1)
  - `7`: JSON string `"..."` (handles `\"` and `\\` escapes; span includes quotes; return `-1` on unterminated string)
  - `8`: number / literal run (contiguous bytes not whitespace, quote, or structural punctuation)
- Store up to `outCap` tokens into `outKinds`/`outStarts`/`outLens`; return total token count (or `-1` on unterminated string).
