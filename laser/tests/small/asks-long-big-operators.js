// Big integers just below and above the length up to which compiled code calculates itself: 64,000 bits.
"use strict";
const add = (a, b) => a + b, sub = (a, b) => a - b, neg = (a) => -a, not = (a) => ~a, less = (a, b) => a < b, cat = (a, b) => `${a}|${b}`, mul = (a, b) => a * b, and = (a, b) => a & b;
const sum = (r) => typeof r === "bigint" ? "b" + BigInt.asUintN(61, r) + (r < 0n) : typeof r === "string" ? "s" + r.length + r.slice(0, 9) + r.slice(-9) : typeof r + r;
const mix = (h, s) => { for (let i = 0; i < s.length; i++) h = (h * 31 + s.charCodeAt(i)) | 0; return h; };
const vals = [0n, 1n, -1n, 3, "x", null, undefined, true, 1.5];
for (const bits of [63n, 64n, 63999n, 64000n, 64001n, 70000n]) vals.push(1n << bits, -(1n << bits) + 1n);
let n = 0, t = 0, all = 0;
for (const f of [add, sub, less, mul, and, cat]) for (const a of vals) for (const b of f === cat ? vals.slice(0, 13) : vals) { n++; try { all = mix(all, sum(f(a, b))); } catch (e) { t++; all = mix(all, e.message); } }
for (const a of vals) for (const f of [neg, not]) { try { all = mix(all, sum(f(a))); } catch (e) { t++; } }
console.log(n, t, all, sum(add("a", vals[vals.length - 2])), sum(add(vals[vals.length - 1], "z")), sum(cat(vals[16], vals[17])));
