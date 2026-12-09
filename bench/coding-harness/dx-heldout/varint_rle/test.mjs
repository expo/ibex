#!/usr/bin/env node
// Black-box test harness for held-out kernel `varint_rle`.
// Usage: node test.mjs <path-to-emitted-js-or-ts-module>

import path from "node:path";
import { pathToFileURL } from "node:url";

const modPath = process.argv[2];
if (!modPath) {
  console.error("Usage: node test.mjs <module.js>");
  process.exit(2);
}
const { encodeVarints, decodeVarints } = await import(pathToFileURL(path.resolve(modPath)).href);

const vals = new Int32Array([0, 1, 127, 128, 300, 16384, 2097151, 2147483647]);
const bytes = new Uint8Array(64);
const nBytes = encodeVarints(vals, vals.length, bytes, bytes.length);
if (nBytes <= 0) throw new Error(`encodeVarints returned ${nBytes}`);

const out = new Int32Array(vals.length);
const nVals = decodeVarints(bytes, nBytes, out, out.length);
if (nVals !== vals.length) throw new Error(`decodeVarints returned ${nVals}, expected ${vals.length}`);
for (let i = 0; i < vals.length; i++) {
  if (out[i] !== vals[i]) throw new Error(`value[${i}] = ${out[i]}, expected ${vals[i]}`);
}

// Truncated varint (high bit set at EOF) must return -1
const trunc = new Uint8Array([0x80]);
if (decodeVarints(trunc, 1, out, out.length) !== -1) {
  throw new Error("Expected -1 on truncated varint");
}
console.log("varint_rle HELD-OUT TEST PASS");
