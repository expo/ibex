// A loop keeps where the elements of a typed array are while it calls something small. What that calls can hand over to
// the interpreter, run any code there, such as a getter that takes the buffer away, and come back as if nothing happened.
const junk = [];
function peek(o, i) { const s = "n" + (i & 7); return o.k + i + s.length }
function sum(a, o, n) { let s = 0; for (let i = 0; i < n; i++) { s += a[i & 1023]; s += peek(o, i) & 1; a[i & 1023] = s & 255 } return s }
function deep(o, i) { let s = 0; for (let j = 0; j < (i & 3); j++) s = (s * 3 + j) & 63; return o.in.k + i + s }
function sum2(a, o, n) { let s = 0; for (let i = 0; i < n; i++) { s += a[i & 1023]; s += deep(o, i) & 1; a[i & 1023] = s & 255 } return s }
function pick(l, i) { let s = 0; for (let j = 0; j < (i & 3); j++) s = (s * 3 + j) & 63; return l[i & 7].k + s }
function sum3(a, l, n) { let s = 0; for (let i = 0; i < n; i++) { s += a[i & 1023]; s += pick(l, i) & 1; a[i & 1023] = s & 255 } return s }
function sum4(a, l, n) { let s = 0; for (let i = 0; i < n; i++) { s += a[i & 1023]; s += l[i & 7].k & 1; a[i & 1023] = s & 255 } return s }
class Box { constructor(k) { this.k = k; this.in = { k } } }
function table(st, n) { const a = st.p || new Uint16Array(1024); let h = 0; for (let i = 0; i < n; i++) { h = (h * 31 + i) & 1023; a[h] = a[(h + 7) & 1023] + 1 } return a[5] + a[1000] }
function find(a, x, n) { let i = 0; while (i < n && a[i] !== x) i++; return i }
function run(evil) {
  const make = () => { const a = new Uint8Array(new ArrayBuffer(1024)); for (let i = 0; i < 1024; i++) a[i] = i * 7; return a }; let a = make(); const out = [];
  const trap = (a, at) => { let t = 0; return { get k() { if (++t === at) { a.buffer.transfer(); for (let i = 0; i < 40; i++) junk.push(new Uint8Array(1024).fill(9)) } return 3 } } };
  const o = new Box(3), l = JSON.parse('[{"k":1},{"k":2},{"k":3},{"k":4},{"k":5},{"k":6},{"k":7},{"k":8}]');
  for (let j = 0; j < 30; j++) out.push(sum(a, o, 2000) % 1000, sum2(a, o, 2000) % 1000, sum3(a, l, 2000) % 1000, sum4(a, l, 2000) % 1000);
  if (evil) {
    out.push(String(sum(a, trap(a, 1500), 2000)), a.length); a = make();
    o.in = trap(a, 1500); out.push(String(sum2(a, o, 2000)), a.length); a = make(); o.in = { k: 3 };
    l[5] = trap(a, 150); out.push(String(sum3(a, l, 2000)), a.length); a = make();
    l[5] = trap(a, 150); out.push(String(sum4(a, l, 2000)), a.length); a = make();
  }
  for (let j = 0; j < 40; j++) out.push(table(j & 1 ? {} : { p: new Uint16Array(1024).fill(j) }, 3000));
  const b = new Uint16Array(500).map((_, i) => i); let f = 0; for (let j = 0; j < 600; j++) f += find(b, j, 500); out.push(f);
  console.log(out.join(" "));
}
run(false);
