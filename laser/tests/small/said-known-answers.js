// Comparisons whose answer is known before: of constants that only show once a value has been looked at, of what is masked, of lengths. Laser S refuses to ask what can only have one answer.
const all = (x, l, t) => [(x & 3) > 5, (x & 3) === 7, (x & 3) >= 0, (x >>> 28) > 20, (x >>> 0) < 0, (x >>> 0) >= 0, (x >>> 31) <= 1, x % 10 > 12, x % 10 < -10, Math.min(x, 3) > 5, Math.max(x, 7) < 7,
  l.length < 0, l.length >= 0, l.length === -1, t.length > -1, t.length !== -5, t.charCodeAt(0) > 70000, t.charCodeAt(0) < 0, (x | 0) > 2147483647, (x | 0) >= -2147483648, (x & 255) <= 255, (x & 255) !== 256, Math.abs(x | 0) >= 0, (l.length & 1) === 2,
  l.indexOf(x) < -1, l.indexOf(x) >= -1, l.push(1) > 0, l.push(1) === 0].map(Number).join('');
for (const x of [0, 1, -1, 7, 2 ** 31, -(2 ** 31), 1.5, NaN, 1e300]) console.log(x, all(x, [x, 2], 'text' + x));
const mixed = (n) => { let three = n > 5 ? {} : 3; let s = ''; for (let i = 0; i < 2; i++) { if (typeof three === 'number') s += [three > 5, three < 5, three >= 3, three <= 2, three === 3, three !== 3, three == 4, 5 < three, -three < 3, three - 3 === 0, three > three - 1]; s += three > 5; s += three < 5; s += three > -1; three = n > 3 ? three : 3; } return s; };
for (let i = 0; i < 9; i++) console.log(mixed(i));
const count = (from, to) => { let n = 0; for (let i = 10; i < 5; i++) n++; for (let i = 3; i > 5; i--) n++; for (let i = from; i <= to; i++) { if (i < from) n += 1000; if (i >= from && i <= to) n++; if (i > to) n += 1000; if (i === i) n++; if (i !== i) n += 1000; } return n; };
console.log(count(0, 9), count(5, 1), count(-3, 3));
const big = (l) => { let n = 0; for (let i = 0; i < l.length; i++) { if (i >= 10) { if (i < 10) n += 100; if (i > 9) n++; if (i === 3) n += 100; } else if (i > 12) n += 100; if (i < l.length) n++; if (i < 0) n += 100; if (l[i] >>> 24 > 255) n += 100; } return n; };
console.log(big([...Array(20).keys()]), big(new Uint8Array(15)));
const kinds = (x) => { const u = new Uint8Array([x])[0], w = new Int8Array([x])[0]; return [u > 255, u < 0, u >= 0, u <= 255, u === 300, w > 127, w < -128, w === 200, w !== 200, u & 1 ? 1 : 0].map(Number).join(''); };
console.log(kinds(3), kinds(255), kinds(-1));
