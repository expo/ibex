// Heap 16
// Loops that create something, and in each of them a longer one that only calculates. The outer one has to find out that it is time to collect, whatever the inner one uses up.
let s = 0; const N = 300, ks = Array.from({ length: N }, (_, i) => i);
const calc = (n, x) => { for (let i = 0; i < n; i++) x = (x * 31 + i) | 0; return x; };
function plain() { for (let k = 0; k < N; k++) { const p = new Uint8Array(100000); p[k % 7] = 1; for (let i = 0; i < p.length; i++) s = (s + p[i] * i) | 0; } }
function long() { for (let k = 0; k < 40; k++) { const p = new Float64Array(100000); p[k] = k; for (let i = 0; i < 262143; i++) s ^= i; s = (s + p[k]) | 0; } }
function three() { for (let h = 0; h < 15; h++) { for (let k = 0; k < 20; k++) { const p = new Uint8Array(100000); p[k] = h; s = calc(5000, s + p[k]); } for (let q = 0; q < 9000; q++) s = (s + q) | 0; } }
function of() { for (const k of ks) { const p = new Uint8Array(100000); p[k] = 1; for (let i = 0; i < 9000; i++) s = (s * 31 + p[k]) | 0; } }
function* some() { for (let k = 0; k < N; k++) { const p = new Uint8Array(100000); p[k] = 1; for (let i = 0; i < 9000; i++) s = (s * 31 + p[k]) | 0; yield p[k]; } }
function each() { ks.forEach((k) => { const p = new Uint8Array(100000); p[k] = 1; for (let i = 0; i < 9000; i++) s = (s * 31 + p[k]) | 0; }); }
function one(k) { if (k >= N) return false; const p = new Uint8Array(100000); p[k] = 1; for (let i = 0; i < 9000; i++) s = (s * 31 + p[k]) | 0; return true; }
function calls() { let k = 0; while (one(k)) k++; }
function texts() { for (let k = 0; k < N; k++) { const t = ("ab" + k).repeat(20000); let n = 0; for (let i = 0; i < 9000; i++) if (t.charCodeAt(i) === 97) n++; s = (s + n) | 0; } }
function lists() { for (let k = 0; k < 60; k++) { const l = []; for (let i = 0; i < 20000; i++) l.push(i ^ k); for (let j = 0; j < 3; j++) for (let i = 0; i < l.length; i++) s = (s + l[i]) | 0; } }
for (const f of [plain, long, three, of, each, calls, texts, lists]) { f(); console.log(f.name, s); }
for (const x of some()) s = (s + x) | 0; console.log("some", s);
// The same where the library has the long loop.
const back = Array.from({ length: 3000 }, (_, i) => (i * 7919) % 3001), ints = new Int32Array(60000), ones = new Array(30000).fill(1), ab = "ab".repeat(8000) + "c"; ones.push(2);
const inside = [(k) => back.slice().sort((x, y) => x - y)[k], (k) => ints.fill(k)[k], () => ones.indexOf(2), () => /a+c|b+c/.test(ab) ? 1 : 2, () => ones.reduce((x, y) => x + y, 0), () => ab.lastIndexOf("ca")];
for (const f of inside) { for (let k = 0; k < N; k++) { const p = new Uint8Array(100000); p[k] = 1; s = (s * 31 + f(k) + p[k]) | 0; } console.log(s); }
