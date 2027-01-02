// Integers, doubles, -0, NaN, bit operations and the places where one turns into another.
function show(...a) { console.log(a.map((x) => String(x)).join(" ")); }
function sign0(x) { return 1 / x; }
const big = 2147483647, neg = -2147483648;
show(big + 1, neg - 1, big * big, neg * neg, big * neg, -neg);
show(big | 0, (big + 1) | 0, (big * big) | 0, 4294967296.5 | 0, -4294967297 | 0, 1e21 | 0, NaN | 0, Infinity | 0);
show(-1 >>> 0, -1 >> 1, -1 >>> 1, 1 << 31, 1 << 32, 1 << 33, 5 << -1, -5 >>> 28, big << 1, 7 ^ -8, 7 & -8, 7 | -8, ~7, ~-1);
show(7 % 3, -7 % 3, 7 % -3, -7 % -3, 5.5 % 2, -5.5 % 2, 5 % 0, 0 % 5, sign0(-4 % 2), sign0(4 % -2), 1e300 % 7, 7 % Infinity);
show(sign0(0 * -1), sign0(-0), sign0(0 - 0), sign0(-0 - 0), sign0(-0 + 0), sign0(-0 + -0), sign0(0 / -5));
function mul(a, b) { return a * b; }
show(sign0(mul(0, -3)), sign0(mul(-3, 0)), sign0(mul(0, 3)), mul(94906267, 94906267), mul(9007199254740991, 2));
let i = 9007199254740990; i++; i++; i++; show(i);
let s = 0; for (let k = 0; k < 100; k++) s += k * 1000003; show(s);
let f = 1; for (let k = 1; k <= 25; k++) f *= k; show(f);
let h = 0; for (let k = 0; k < 1000; k++) h = (h * 31 + k) | 0; show(h);
let u = 1; for (let k = 0; k < 100; k++) u = (u * 1664525 + 1013904223) >>> 0; show(u);
let x = 0.1; for (let k = 0; k < 10; k++) x += 0.1; show(x, x === 1.1, x > 1.1);
show(0.1 + 0.2, 1 / 3, 100 / 3, 1e21, 1e-7, 123456789012345680000, 1.5e300, 5e-324, 0.000001, 1e20, -1e-7, 1.7976931348623157e308, 4.35, 0.1 * 3);
show(Math.floor(-0.5), sign0(Math.floor(-0)), Math.ceil(-0.5), sign0(Math.ceil(-0.5)), Math.trunc(-1.7), Math.round(2.5), Math.round(-2.5), Math.round(0.49999999999999994), sign0(Math.round(-0.2)), Math.round(1e15 + 0.5));
show(Math.max(1, 2, 3), Math.min(1, 2, 3), Math.max(), Math.min(), Math.max(1, NaN), Math.min(NaN, 1), sign0(Math.max(-0, 0)), sign0(Math.min(0, -0)), Math.max(1.5, 2), Math.min(-1, 1.5));
show(Math.abs(-5), Math.abs(5.5), Math.abs(-5.5), sign0(Math.abs(-0)), Math.sign(-3), Math.sign(0), sign0(Math.sign(-0)), Math.sign(2.5), Math.sign(NaN));
show(Math.imul(0xffffffff, 5), Math.imul(123456789, 987654321), Math.clz32(1), Math.clz32(0), Math.fround(5.5), Math.fround(5.05), Math.hypot(3, 4), Math.hypot(), Math.hypot(1, 2, 3), Math.sqrt(2), Math.sqrt(-1), Math.pow(2, 10), 2 ** -1, 2 ** 0.5, (-8) ** 3);
show(NaN === NaN, NaN !== NaN, 0 === -0, 1 < NaN, 1 > NaN, NaN <= NaN, !(1 < NaN), null >= 0, undefined >= 0, null + 1, undefined + 1, true + true, +true, +null, +undefined, -"5", +"", +" 12 ", +"1e3", +"0x1f", +"abc", +"-Infinity");
function cmp(a, b) { return (a < b) + "," + (a <= b) + "," + (a > b) + "," + (a >= b) + "," + (a === b) + "," + (a == b); }
show(cmp(1, 2), cmp(2, 1), cmp(1, 1), cmp(NaN, 1), cmp(1.5, 1), cmp(-0, 0));
function count(n) { let c = 0; for (let j = n; j > 0; j = Math.floor(j / 2)) c++; return c; }
show(count(1000), count(0), count(1e9), count(2 ** 40));
function negate(n) { return -n; }
show(negate(5), sign0(negate(0)), negate(-2147483648), negate(1.5));
function dec(n) { let k = n; k--; --k; k -= 3; return k; }
show(dec(1), dec(-9007199254740991 + 10), dec(0.5));
function post(n) { let k = n; const a = k++; const b = ++k; return a * 100 + b; }
show(post(1), post(1.5));
let t = 5; t += 2; t -= 1; t *= 3; t /= 4; t %= 3; t **= 2; show(t); t = 6; t <<= 3; t >>= 1; t >>>= 1; t |= 1; t &= 13; t ^= 5; show(t);
show((25).toString(2), (255).toString(16), (-255).toString(36), (3.14159).toFixed(2), (1.005).toFixed(2), (0).toFixed(1), (-1.5).toFixed(0), (1e21).toFixed(2), (12345.678).toFixed(1));
show(Number.isInteger(5), Number.isInteger(5.5), Number.isInteger(NaN), Number.isFinite(1 / 0), isNaN(NaN), Number.isNaN(1), isFinite(1), Number("42"), Number("4 2"), Number(true), Number.MAX_SAFE_INTEGER, Number.EPSILON);
// Counting on from the last integers that are exact.
let edge = 9007199254740991;
edge++;
for (let i = 1; i < 6; i += 2) { console.log("edge " + edge); edge += i; }
console.log("edge " + edge);
let under = -9007199254740991;
for (let i = 0; i < 4; i++) { under -= 3; console.log("under " + under); }
let half = 4503599627370495;
for (let i = 0; i < 4; i++) half++;
console.log("half " + half);
// The sign of zero shows when it is printed by itself, and nowhere else.
const minus = (x) => -x;
console.log(minus(0), minus(1), 0 * -1, "" + minus(0), String(-0), [-0].join(), minus(0) + 0);
// A range that rounds to nothing but zero.
function near(l, i) { const x = l[i]; return x === undefined ? -7 : x; }
for (const x of [0.25, -0.25, 0, -0.5]) console.log(near([1.5, 2.5], x), near([8, 9], x * 2 - x * 2));
