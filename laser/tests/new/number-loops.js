// Loops over numbers, which s/fast.lsr does: every kind of list, integers that grow too large, fractions, holes, ends of lists, and ways out.
const N = 700, out = [];
const show = (name, x) => out.push(name + " " + (Object.is(x, -0) ? "-0" : typeof x === "object" ? Array.from(x).slice(0, 12).join() + ";" + x.length : String(x)));
function sum(a) { let s = 0; for (let i = 0; i < a.length; i++) s += a[i]; return s; }
function sumTo(a, n) { let s = 0; for (let i = 0; i < n; i++) s += a[i]; return s; }
function fill(a, f) { for (let i = 0; i < a.length; i++) a[i] = f * i - 300; return a; }
const kinds = [Int8Array, Uint8Array, Int16Array, Uint16Array, Int32Array, Uint32Array, Float32Array, Float64Array];
for (const K of kinds) { const a = fill(new K(N), 1.5); show(K.name, a); show("sum", sum(a)); }
{ const a = []; for (let i = 0; i < N; i++) a.push(i / 3); show("list", sum(a)); a[N - 5] = undefined; show("undefined inside", sum(a)); delete a[N - 9]; show("hole", sum(a)); }
show("behind the end", sumTo(new Int32Array(N), N + 1)); show("text inside", sumTo([...new Array(N).fill(1), "x", 2], N + 2));
function grow(n) { let x = 1, i = 0; while (i < n) { x = x * 3 + 1; i++; } return x; } show("grows", grow(600));
function big(n) { let x = 2147483000, i = 0; for (; i < n; i++) x += 5; return x; } show("over 31 bits", big(N));
function small(n) { let x = -2147483000; for (let i = 0; i < n; i++) x -= 5; return x; } show("under", small(N));
function neg(n) { let z = 0; for (let i = 0; i < n; i++) z = (i - n) * 0; return z; } show("minus zero", neg(N));
function minus(n) { let z = 1; for (let i = n; i > 0; i--) z = -(i - 1); return z; } show("minus zero too", minus(N));
function hash(a) { let h = 0x811c9dc5; for (let i = 0; i < a.length; i++) { h ^= a[i]; h = Math.imul(h, 0x01000193) >>> 0; } return h; } show("fnv", hash(fill(new Uint8Array(N), 7)));
function adler(a) { let x = 1, y = 0; for (let i = 0; i < a.length; i++) { x = (x + a[i]) % 65521; y = (y + x) % 65521; } return (y << 16 | x) >>> 0; } show("adler", adler(fill(new Uint8Array(N), 5)));
function shifts(n) { let s = 0; for (let i = 0; i < n; i++) s = (s + (i << 27) + (i >> 1) + (-i >>> 3) ^ i * 77777) | 0; return s; } show("shifts", shifts(N));
function filter(f, u, idx) { let k = 0; for (let i = 0; i < f.length; i++) if (u[i * 4 + 3] !== 0 && f[i] >= 150 && (1 << u[i * 4 + 2] & 21) !== 0) if (k < idx.length) { idx[k] = i; k++; } return k; }
{ const u = new Uint32Array(N * 4), f = new Float64Array(N), idx = new Uint32Array(150); for (let i = 0; i < N; i++) { u[i * 4 + 2] = i & 7; u[i * 4 + 3] = i & 3; f[i] = i * 37 % 400; } show("filter", filter(f, u, idx)); show("which", idx); }
function spring(n) { let x = 1, v = 0; const o = new Float64Array(n); for (let i = 0; i < n; i++) { const t = i / 60; o[i] = Math.exp(-2 * t) * (Math.cos(5 * t) + 0.4 * Math.sin(5 * t)) + Math.sqrt(t) - Math.abs(-t) + Math.max(t, 0.5) * Math.min(t, 3) + Math.floor(t) + Math.ceil(t) + Math.trunc(t) + Math.fround(t) + Math.log(t + 1); x += v; v -= o[i]; } return x + sum(o); } show("spring", spring(N));
function code(s) { let n = 0; for (let i = 0; i < s.length; i++) { const c = s.charCodeAt(i); if (c === 32 || c > 100) n += c; else n--; } return n; } show("text", code("some words and more ".repeat(40))); show("wide text", code("\u0416 wide ".repeat(100)));
function nested(n) { let s = 0; for (let i = 0; i < n; i++) for (let j = i; j < n; j++) { if ((i ^ j) & 1) continue; s += i * j; if (s > 1e15) return -1; } return s; } show("nested", nested(90));
function breaks(a, x) { let i = 0; for (;;) { if (i >= a.length) return -1; if (a[i] === x) break; i++; } return i; } show("found", breaks(fill(new Float64Array(N), 1), 250)); show("not found", breaks(fill(new Float64Array(N), 1), 0.5));
function equal(a, x) { let n = 0, m = 0, k = 0; for (let i = 0; i < a.length; i++) { if (a[i] === x) n++; if (a[i] !== x) m++; if (a[i] === 3) k += 2; else if (a[i] !== 4) k--; if (i === x) k += 9; if (i != 7) k += 0.5; if (!(i <= x)) k += 3; if (!(a[i] > x)) k += 5; } return [n, m, k]; } show("equal", equal(fill(new Float64Array(N), 1), 5)); show("equal", equal(fill(new Int32Array(N), 1), 5));
function sieve(n) { const a = new Uint8Array(n + 1); let c = 0; for (let i = 2; i <= n; i++) { if (a[i]) continue; c++; for (let j = i * i; j <= n; j += i) a[j] = 1; } return c; } show("primes", sieve(5000));
let g = 0, arr = new Int16Array(N); function globals() { for (let i = 0; i < arr.length; i++) { arr[i] = i * 100; g += arr[i]; } return g; } show("globals", globals()); show("globals again", globals()); arr = new Float32Array(N); show("another list", globals());
const mem = { data: new Uint8Array(N), at: 3, sum(n) { let s = 0; for (let i = 0; i < n; i++) s += this.data[i] + this.at; return s; } }; fill(mem.data, 1); show("fields", mem.sum(N)); mem.at = 0.5; show("fields changed", mem.sum(N)); mem.data = [1, 2, 3]; show("other field", mem.sum(4));
function swap(a) { let x = 1, y = 2, z = 0.5; for (let i = 0; i < 601; i++) { [x, y, z] = [y, z, x]; a[i % 3] = x; } return [x, y, z]; } show("swaps", swap([0, 0, 0]));
function bools(n) { let t = false, c = 0; for (let i = 0; i < n; i++) { const e = i % 3 === 0; t = i > 5 ? !e : e; if (t) c++; } return c + "" + t; } show("booleans", bools(N));
function late(n) { let last; for (let i = 0; i < n; i++) last = i * 0.5; return last; } show("last", late(N)); function never(n) { let last; for (let i = 0; i < n; i++) if (i > 1e6) last = i; return last; } show("never set", never(N));
function mixed(a) { let s = 0; for (let i = 0; i < a.length; i++) { const x = a[i]; if (x === undefined) s += 1000; else s += x; } return s; } { const a = new Array(N).fill(2); a[650] = undefined; show("mixed", mixed(a)); }
function nan(n) { let s = 0; const a = new Float64Array(n); for (let i = 0; i < n; i++) { a[i] = 0 / (i - i); if (a[i] !== a[i]) s++; if (!(a[i] < 1)) s++; if (a[i] >= 1) s += 100; } return s; } show("nan", nan(N));
function kinds2(a) { let s = 0; for (let i = 0; i < a.length; i++) s = s * 31 + a[i] | 0; return s; } for (let k = 0; k < 6; k++) for (const K of kinds) show("many kinds", kinds2(fill(new K(400), k)));
function ndiv(n) { let s = 0; for (let i = 1; i < n; i++) s += (n / i | 0) + n % i + (i * 2) ** 2 / 4; return s; } show("divisions", ndiv(N)); function mods(n) { let s = 0; for (let i = -n; i < n; i++) s += i % 7 + 1 / (i % 5); return s; } show("rests", mods(N));
function throws(a) { let s = 0; for (let i = 0; ; i++) { s += a[i].x === undefined ? 1 : 0; } } try { throws(new Array(500).fill(1)); } catch (e) { show("throws", e.constructor.name); }
function crc(a) { const t = new Uint32Array(256); for (let i = 0; i < 256; i++) { let c = i; for (let k = 8; k--;) c = c & 1 ? 0xedb88320 ^ c >>> 1 : c >>> 1; t[i] = c; } let c = -1; for (let i = 0; i < a.length; i++) c = t[(c ^ a[i]) & 255] ^ c >>> 8; return ~c >>> 0; } show("crc", crc(fill(new Uint8Array(N), 3)));
console.log(out.join("\n"));
