// Heap 8
// Functions that compiled code gives up on each time, since a number is none that a list can have. The interpreter does the rest, and what it creates has to be collected:
// in a loop that seems to create nothing, at the top and in a function, and within one call that lasts long.
const a = new Uint8Array(400); for (let i = 0; i < 400; i++) a[i] = (i * 7) % 11 < 9 ? 5 : i & 255;
function total(at, n, by) { let t = 0; for (let i = 0; i < n; i++) t = (t + a[at + i * 1 - by] + a[at - by + i]) | 0; return t; }
const far = [0, 3, 50, 390, 400, 401, 2 ** 31, 2 ** 52, 2 ** 53, -1, -5, -(2 ** 53)];
let s = 0; for (let r = 0; r < 3000; r++) for (const x of far) s = (s + total(x, r % 40, r % 5)) | 0;
console.log(s);
function main() {
  const b = new Uint8Array(400); for (let i = 0; i < 400; i++) b[i] = i & 255;
  function sum(at, n, by) { let t = 0; for (let i = 0; i < n; i++) t = (t + b[at + i * 1 - by] + b[at - by + i]) | 0; return t; }
  let s = 0; for (let r = 0; r < 3000; r++) for (const x of far) s = (s + sum(x, r % 40, r % 5)) | 0;
  return s;
}
console.log(main());
function once(at, n, by) { let t = 0; for (let i = 0; i < n; i++) t = (t + a[at + (i & 255) - by] + (at > 5 ? 1 : 2)) | 0; return t; }
s = 0; for (const x of [0, 3, 2 ** 53, 0.5]) s = (s + once(x, 700000, 1)) | 0;
console.log(s);
