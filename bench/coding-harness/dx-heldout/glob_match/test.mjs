#!/usr/bin/env node
// Black-box test harness for held-out kernel `glob_match`.
// Usage: node test.mjs <path-to-emitted-js-or-ts-module>

import path from "node:path";
import { pathToFileURL } from "node:url";

const modPath = process.argv[2];
if (!modPath) {
  console.error("Usage: node test.mjs <module.js>");
  process.exit(2);
}
const { matchGlob } = await import(pathToFileURL(path.resolve(modPath)).href);
const te = new TextEncoder();

const cases = [
  ["src/*.ts", "src/main.ts", 1],
  ["src/*.ts", "src/a/main.ts", 0],
  ["src/**/*.ts", "src/a/b/main.ts", 1],
  ["src/**/*.ts", "src/main.ts", 0],
  ["a?c", "abc", 1],
  ["a?c", "a/c", 0],
  ["**/.env*", "app/.env.local", 1],
  ["**", "", 1],
  ["foo", "foobar", 0],
];

for (const [p, t, exp] of cases) {
  const pb = te.encode(p);
  const tb = te.encode(t);
  const got = matchGlob(pb, pb.length, tb, tb.length);
  if (got !== exp) {
    throw new Error(`matchGlob(${JSON.stringify(p)}, ${JSON.stringify(t)}) = ${got}, expected ${exp}`);
  }
}
console.log("glob_match HELD-OUT TEST PASS");
