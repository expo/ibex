// Typed arrays: conversion on the way in, views, and reading and writing past the end.
const j = (a) => { let s = ""; for (const x of a) s += x + ";"; return s; };
const vals = [0, 1, -1, 127, 128, 255, 256, -129, 32768, 65535, 65536, 2147483648, 4294967295, 4294967296, 1.5, -1.5, 0.5, 254.5, 255.5, NaN, Infinity, -Infinity, 1e20];
const i8 = new Int8Array(vals.length), u8 = new Uint8Array(vals.length), c8 = new Uint8ClampedArray(vals.length), i16 = new Int16Array(vals.length), u16 = new Uint16Array(vals.length);
const i32 = new Int32Array(vals.length), u32 = new Uint32Array(vals.length), f32 = new Float32Array(vals.length), f64 = new Float64Array(vals.length);
for (let i = 0; i < vals.length; i++) { const v = vals[i]; i8[i] = v; u8[i] = v; c8[i] = v; i16[i] = v; u16[i] = v; i32[i] = v; u32[i] = v; f32[i] = v; f64[i] = v; }
console.log(j(i8)); console.log(j(u8)); console.log(j(c8)); console.log(j(i16)); console.log(j(u16)); console.log(j(i32)); console.log(j(u32)); console.log(j(f32)); console.log(j(f64));
const n = new Int32Array([5, 3, 9, 1]); console.log(j(n), n.length, n[4], n[-1], n[4] === undefined); n[10] = 5; n[-1] = 5; console.log(n.length);
const sub = n.subarray(1, 3); sub[0] = 77; console.log(j(sub), j(n), sub.length, j(n.subarray(2)), j(n.subarray(-1)), n.subarray(3, 1).length);
const cp = n.slice(1); cp[0] = 0; console.log(j(cp), j(n)); n.set(cp, 1); console.log(j(n)); n.fill(4); console.log(j(n)); n.fill(1, 1, 3); console.log(j(n));
const idx = Uint32Array.from({ length: 10 }, (_, i) => i).sort((a, b) => ((a * 7) % 10) - ((b * 7) % 10)); console.log(j(idx));
console.log(j(new Float64Array([3, 1, 2]).sort()), j(new Int32Array([3, -1, 2]).sort()), new Float64Array(3).indexOf(0), new Int32Array([1, 2]).indexOf(7));
let t = 0; for (let i = 0; i < f64.length; i++) if (f64[i] < 1e9) t += f64[i]; console.log(t);
const a = new Float64Array(4); a[0] = -0; console.log(1 / a[0], 1 / a[1]); a[1] = 0.1; a[2] = a[0] + a[1]; a[3] = a[2] * 3; console.log(j(a));
const w = new Uint32Array(2); w[0] = -1; w[1] = w[0] + 1; console.log(w[0], w[1], w[0] | 0, w[0] >>> 1); w[0]++; console.log(w[0]); w[0]--; console.log(w[0]); w[1] += 2.7; console.log(w[1]);
function past(e) { let i = 0, s = 0, x = e[0]; while (i < e.length) { s += x; x = e[++i]; } return s; } console.log(past(new Float64Array([1, 2, 3.5])));
function get(arr, i) { return arr[i]; } console.log(get(i32, 3) + get(f64, 14), get(u8, 5));
const hash = new Int32Array(8).fill(-1); hash[Math.floor(3.7) % 8] = 2; hash[(1 / 3) * 9] = 6; console.log(j(hash));
