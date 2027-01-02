// Loops over arrays in variables that are read again in each turn, and with calls that only calculate.
let W = new Uint32Array(64), K = new Uint32Array(64), late, plain = [];
for (let i = 0; i < 64; i++) K[i] = Math.imul(i + 1, 0x9e3779b1);
const rotr = (x, n) => x << 32 - n | x >>> n, ch = (a, b, c) => a & b ^ ~a & c, clamp = x => x > 1000 ? 1000 : x < 0 ? 0 : x;
function mix(seed) {
  for (let i = 0; i < 16; i++) W[i] = Math.imul(seed + i, 2654435761);
  for (let i = 16; i < 64; i++) { const a = W[i - 15], b = W[i - 2]; W[i] = (rotr(a, 7) ^ a >>> 3) + W[i - 7] + (rotr(b, 17) ^ b >>> 10) + W[i - 16] | 0 }
  let x = seed, y = 1, z = 2;
  for (let i = 0; i < 64; i++) { const t = (z + ch(x, y, z) + rotr(x, 6) + K[i] | 0) + W[i] | 0; z = y; y = x; x = t }
  return x ^ y ^ z;
}
let out = [], sum = 0; for (let i = 0; i < 40; i++) sum = Math.imul(sum, 31) + mix(i) | 0; out.push(sum);
function copier(first) {
  let buf = first, at = 0;
  const grow = n => { if (n > buf.length) { const b = new Uint8Array(Math.max(buf.length * 2, n)); b.set(buf); buf = b } };
  return {
    put(x) { grow(at + 1); buf[at++] = x }, swap(b) { buf = b },
    again(back, n) { grow(at + n); const end = at + n; for (; at < end; ++at) buf[at] = buf[at - back]; return at },
    sum() { let s = 0; for (let i = 0; i < at; i++) s = s * 3 + buf[i] & 0xffffff; return s }, all() { let s = 0; for (let i = 0; i < buf.length; i++) s += buf[i]; return s },
  };
}
const c = copier(new Uint8Array(4)); for (let i = 0; i < 7; i++) c.put(i * 37);
for (const [b, n] of [[7, 20], [1, 50], [3, 9], [64, 64], [2, 1], [5, 0], [9, 300]]) out.push(c.again(b, n), c.sum());
c.swap(new Uint8Array(3)); out.push(c.sum(), c.all()); c.swap([1, 2, 3, 4.5]); out.push(c.sum(), c.all()); c.swap("text"); out.push(c.all());
c.swap(null); try { out.push(c.all()) } catch (e) { out.push(e instanceof TypeError) }
c.swap({ length: 3, 0: 5, 1: 6, 2: 7 }); out.push(c.all());
const total = () => { let s = 0; for (let i = 0; i < late.length; i++) s += clamp(late[i]); return s };
try { out.push(total()) } catch (e) { out.push(e instanceof TypeError) }
late = new Int32Array([5, -5, 5000, 7]); out.push(total()); out.push(total()); late = new Float64Array([1.5, NaN, Infinity, -0]); out.push(total()); late = [1, 2, , 3]; out.push(total()); late = [1, 2, 3]; out.push(total());
const fill = n => { for (let i = 0; i < n; i++) plain[i] = i * 2; let s = 0; for (let i = 0; i < plain.length; i++) s += plain[i]; return s };
out.push(fill(10), fill(5)); plain = [9, 9, 9, 9]; out.push(fill(3)); plain = Object.freeze([1, 2, 3]); try { fill(3); out.push("no") } catch (e) { out.push(e instanceof TypeError) }
W = new Uint32Array(20); out.push(mix(3)); W = K; out.push(mix(3)); W = new Uint32Array(64); out.push(mix(3) === mix(3));
let u = new Uint8Array(30); const same = (p, q, n) => { let k = 0; for (; k < n && u[p + k] === u[q + k]; k++); return k };
for (let i = 0; i < 30; i++) u[i] = i % 9; out.push(same(0, 9, 21), same(0, 9, 30), same(1, 9, 5)); u = new Uint16Array(30); out.push(same(0, 9, 21));
{ let tdz = 0; const f = () => { let s = 0; for (let i = 0; i < 4; i++) s += soon[i]; return s }; try { f() } catch (e) { out.push(e instanceof ReferenceError) } const soon = new Uint8Array([1, 2, 3, 4]); out.push(f() + tdz) }
console.log(out.join("\n"));
