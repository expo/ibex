#!/usr/bin/env node
// Black-box test harness for held-out kernel `utf8_json_scan`.
// Usage: node test.mjs <path-to-emitted-js-or-ts-module>

import path from "node:path";
import { pathToFileURL } from "node:url";

const modPath = process.argv[2];
if (!modPath) {
  console.error("Usage: node test.mjs <module.js>");
  process.exit(2);
}
const { scanJsonTokens } = await import(pathToFileURL(path.resolve(modPath)).href);
const te = new TextEncoder();

function runCase(input, expected) {
  const buf = te.encode(input);
  const kinds = new Int32Array(128);
  const starts = new Int32Array(128);
  const lens = new Int32Array(128);
  const n = scanJsonTokens(buf, buf.length, kinds, starts, lens, 128);
  if (expected === -1) {
    if (n !== -1) throw new Error(`Expected -1 for ${JSON.stringify(input)}, got ${n}`);
    return;
  }
  const got = [];
  for (let i = 0; i < n; i++) {
    got.push([kinds[i], new TextDecoder().decode(buf.subarray(starts[i], starts[i] + lens[i]))]);
  }
  if (JSON.stringify(got) !== JSON.stringify(expected)) {
    throw new Error(`Mismatch for ${input}:\n  got: ${JSON.stringify(got)}\n  exp: ${JSON.stringify(expected)}`);
  }
}

runCase('{"a": [1, "x\\"y", true]}', [
  [1, "{"], [7, '"a"'], [5, ":"], [3, "["], [8, "1"], [6, ","], [7, '"x\\"y"'], [6, ","], [8, "true"], [4, "]"], [2, "}"],
]);
runCase('{"esc":"\\\\"}', [[1, "{"], [7, '"esc"'], [5, ":"], [7, '"\\\\"'], [2, "}"]]);
runCase('{"unterminated', -1);
console.log("utf8_json_scan HELD-OUT TEST PASS");
