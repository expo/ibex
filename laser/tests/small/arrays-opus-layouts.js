// Made by a script: the same steps on lists of one kind each, so that compiled code keeps each in a layout of its own. Each has functions of its own for that.
let seed = 99; const r = (n) => { seed = (Math.imul(seed, 1103515245) + 12345) >>> 0; return (seed >>> 9) % n; };
class Thing { constructor(a, b) { this.a = a; this.b = b; } toString() { return "T" + this.a; } }
let sum = 0, asked = 0; const mix = (s) => { for (let i = 0; i < s.length; i++) sum = (Math.imul(sum, 31) + s.charCodeAt(i)) >>> 0; };

// ---- ints
const ints_text = (l) => { let s = l.length + ":"; for (let i = 0; i < l.length; i++) { if (!(i in l)) { s += "_,"; continue; } const x = l[i]; s += (x) + ","; } return s; };
function ints_new(n) { const l = []; for (let i = 0; i < n; i++) l.push(r(2000) - 1000); return l; }
function ints_holes(n) { const l = new Array(n); for (let i = 0; i < n; i++) if (r(4)) l[i] = r(2000) - 1000; return l; }
function ints_step(l, what) {
  const n = l.length, i = r(n + 3) - 1, j = r(n + 4) - 2;
  switch (what) {
    case 0: return ints_text(l.slice(i, j)); case 1: return ints_text(l.splice(i, r(4), r(2000) - 1000)); case 2: return ints_text(l.splice(i, r(4), r(2000) - 1000, r(2000) - 1000, r(2000) - 1000)); case 3: return ints_text(l.splice(i));
    case 4: return ints_text(l.concat(ints_new(r(6)), r(2000) - 1000, l)); case 5: return ints_text(l.concat(ints_new(r(40)))); case 6: return ints_text(l.reverse()); case 7: return ints_text(l.toReversed());
    case 8: return ints_text(l.fill(r(2000) - 1000, i, j)); case 9: return ints_text(l.copyWithin(i, j, j + r(9))); case 10: if (!n) return "0"; return ints_text(l.with(r(n), r(2000) - 1000)); case 11: return ints_text(l.toSpliced(i, r(3), r(2000) - 1000, r(2000) - 1000));
    case 12: return ints_text(l.toSorted((a, b) => a - b)); case 13: return ints_text(l.sort((a, b) => a - b)); case 14: return ints_text(l.toSorted()); case 15: return ints_text(l.sort());
    case 16: { const x = n ? l[r(n)] : r(2000) - 1000; return l.indexOf(x) + " " + l.lastIndexOf(x) + " " + l.includes(x) + " " + l.indexOf(x, i) + " " + l.lastIndexOf(x, j) + " " + l.includes(x, i); }
    case 17: { const x = r(2000) - 1000; return l.indexOf(x) + " " + l.lastIndexOf(x) + " " + l.includes(x); }
    case 18: return ints_text(l.map((x) => x | 0)); case 19: return ints_text(l.filter((x, i) => i % 3 !== 1)); case 20: return ints_text(l.flatMap((x, i) => i & 1 ? [x, x] : [])); case 21: return ints_text([l, ints_new(3), l].flat());
    case 22: return l.push(r(2000) - 1000, r(2000) - 1000) + ""; case 23: return l.unshift(r(2000) - 1000) + ""; case 24: return l.unshift(r(2000) - 1000, r(2000) - 1000, r(2000) - 1000) + ""; case 25: { if (!n) return "-"; const x = l.shift(); return x === undefined ? "u" : String(x); }
    case 26: { if (!n) return "-"; const x = l.pop(); return x === undefined ? "u" : String(x); } case 27: return l.join("+") + String(l); case 28: { const x = l.at(i - 1); return x === undefined ? "u" : String(x); }
    case 29: { let s = ""; for (const [i, x] of l.entries()) s += i + ":" + (x === undefined ? "u" : x); return s; } case 30: return ints_text(Array.from(l)) + ints_text(Array.from(l, (x) => x | 0));
    case 31: return l.findIndex((x, i) => i === 3) + " " + l.findLastIndex((x, i) => i < 5) + l.some((x) => x === null) + l.every((x) => x !== null); case 32: { let s = 0; l.forEach((x, i, all) => { s += i; if (i === 2 && all.length < 30) all.push(r(2000) - 1000); }); return s + ""; }
    case 33: return l.reduce((a, x, i) => a + i + (x), "") + l.reduceRight((a, x, i) => a + i, ""); case 34: { let c = 0; l.sort((a, b) => { if (++c === 5) l.push(r(2000) - 1000); return 0; }); return ints_text(l); }
    case 35: { let c = 0; l.sort((a, b) => { if (++c === 5) l.length = 2; return 0; }); return ints_text(l); } case 36: return ints_text([...l, ...l]); case 37: { l.length = r(n + 1); return ""; } case 38: return ints_text(l.flat()); default: return ints_text(Array.of(r(2000) - 1000, r(2000) - 1000));
  }
}
for (let round = 0; round < 40; round++) {
  const plain = ints_new(r(3) ? r(12) : r(90)); let l = plain;
  for (let step = 0; step < 25; step++) { const what = r(40), s = what + " " + ints_step(l, what) + "|" + ints_text(l); mix(s); if (l.length > 300) l.length = 5; }
  if (round % 8 === 7) console.log("ints", round, sum);
}
for (let round = 0; round < 30; round++) { const l = ints_holes(r(12)); let s = ""; for (const what of [0, 4, 7, 10, 11, 14, 16, 18, 19, 21, 27, 28, 9, 6, 1, 25, 23, 26, 38]) { try { s = what + " " + ints_step(l, what) + "|" + ints_text(l); } catch (e) { s = e.name; } mix(s); } if (round % 10 === 9) console.log("ints with holes", round, sum); }

// ---- words
const words_text = (l) => { let s = l.length + ":"; for (let i = 0; i < l.length; i++) { if (!(i in l)) { s += "_,"; continue; } const x = l[i]; s += (x) + ","; } return s; };
function words_new(n) { const l = []; for (let i = 0; i < n; i++) l.push((r(65536) * 65536 + r(65536)) >>> 0); return l; }
function words_holes(n) { const l = new Array(n); for (let i = 0; i < n; i++) if (r(4)) l[i] = (r(65536) * 65536 + r(65536)) >>> 0; return l; }
function words_step(l, what) {
  const n = l.length, i = r(n + 3) - 1, j = r(n + 4) - 2;
  switch (what) {
    case 0: return words_text(l.slice(i, j)); case 1: return words_text(l.splice(i, r(4), (r(65536) * 65536 + r(65536)) >>> 0)); case 2: return words_text(l.splice(i, r(4), (r(65536) * 65536 + r(65536)) >>> 0, (r(65536) * 65536 + r(65536)) >>> 0, (r(65536) * 65536 + r(65536)) >>> 0)); case 3: return words_text(l.splice(i));
    case 4: return words_text(l.concat(words_new(r(6)), (r(65536) * 65536 + r(65536)) >>> 0, l)); case 5: return words_text(l.concat(words_new(r(40)))); case 6: return words_text(l.reverse()); case 7: return words_text(l.toReversed());
    case 8: return words_text(l.fill((r(65536) * 65536 + r(65536)) >>> 0, i, j)); case 9: return words_text(l.copyWithin(i, j, j + r(9))); case 10: if (!n) return "0"; return words_text(l.with(r(n), (r(65536) * 65536 + r(65536)) >>> 0)); case 11: return words_text(l.toSpliced(i, r(3), (r(65536) * 65536 + r(65536)) >>> 0, (r(65536) * 65536 + r(65536)) >>> 0));
    case 12: return words_text(l.toSorted((a, b) => a < b ? -1 : a > b ? 1 : 0)); case 13: return words_text(l.sort((a, b) => a < b ? -1 : a > b ? 1 : 0)); case 14: return words_text(l.toSorted()); case 15: return words_text(l.sort());
    case 16: { const x = n ? l[r(n)] : (r(65536) * 65536 + r(65536)) >>> 0; return l.indexOf(x) + " " + l.lastIndexOf(x) + " " + l.includes(x) + " " + l.indexOf(x, i) + " " + l.lastIndexOf(x, j) + " " + l.includes(x, i); }
    case 17: { const x = (r(65536) * 65536 + r(65536)) >>> 0; return l.indexOf(x) + " " + l.lastIndexOf(x) + " " + l.includes(x); }
    case 18: return words_text(l.map((x) => x >>> 0)); case 19: return words_text(l.filter((x, i) => i % 3 !== 1)); case 20: return words_text(l.flatMap((x, i) => i & 1 ? [x, x] : [])); case 21: return words_text([l, words_new(3), l].flat());
    case 22: return l.push((r(65536) * 65536 + r(65536)) >>> 0, (r(65536) * 65536 + r(65536)) >>> 0) + ""; case 23: return l.unshift((r(65536) * 65536 + r(65536)) >>> 0) + ""; case 24: return l.unshift((r(65536) * 65536 + r(65536)) >>> 0, (r(65536) * 65536 + r(65536)) >>> 0, (r(65536) * 65536 + r(65536)) >>> 0) + ""; case 25: { if (!n) return "-"; const x = l.shift(); return x === undefined ? "u" : String(x); }
    case 26: { if (!n) return "-"; const x = l.pop(); return x === undefined ? "u" : String(x); } case 27: return l.join("+") + String(l); case 28: { const x = l.at(i - 1); return x === undefined ? "u" : String(x); }
    case 29: { let s = ""; for (const [i, x] of l.entries()) s += i + ":" + (x === undefined ? "u" : x); return s; } case 30: return words_text(Array.from(l)) + words_text(Array.from(l, (x) => x >>> 0));
    case 31: return l.findIndex((x, i) => i === 3) + " " + l.findLastIndex((x, i) => i < 5) + l.some((x) => x === null) + l.every((x) => x !== null); case 32: { let s = 0; l.forEach((x, i, all) => { s += i; if (i === 2 && all.length < 30) all.push((r(65536) * 65536 + r(65536)) >>> 0); }); return s + ""; }
    case 33: return l.reduce((a, x, i) => a + i + (x), "") + l.reduceRight((a, x, i) => a + i, ""); case 34: { let c = 0; l.sort((a, b) => { if (++c === 5) l.push((r(65536) * 65536 + r(65536)) >>> 0); return 0; }); return words_text(l); }
    case 35: { let c = 0; l.sort((a, b) => { if (++c === 5) l.length = 2; return 0; }); return words_text(l); } case 36: return words_text([...l, ...l]); case 37: { l.length = r(n + 1); return ""; } case 38: return words_text(l.flat()); default: return words_text(Array.of((r(65536) * 65536 + r(65536)) >>> 0, (r(65536) * 65536 + r(65536)) >>> 0));
  }
}
for (let round = 0; round < 40; round++) {
  const plain = words_new(r(3) ? r(12) : r(90)); let l = plain;
  for (let step = 0; step < 25; step++) { const what = r(40), s = what + " " + words_step(l, what) + "|" + words_text(l); mix(s); if (l.length > 300) l.length = 5; }
  if (round % 8 === 7) console.log("words", round, sum);
}
for (let round = 0; round < 30; round++) { const l = words_holes(r(12)); let s = ""; for (const what of [0, 4, 7, 10, 11, 14, 16, 18, 19, 21, 27, 28, 9, 6, 1, 25, 23, 26, 38]) { try { s = what + " " + words_step(l, what) + "|" + words_text(l); } catch (e) { s = e.name; } mix(s); } if (round % 10 === 9) console.log("words with holes", round, sum); }

// ---- large
const large_text = (l) => { let s = l.length + ":"; for (let i = 0; i < l.length; i++) { if (!(i in l)) { s += "_,"; continue; } const x = l[i]; s += (x) + ","; } return s; };
function large_new(n) { const l = []; for (let i = 0; i < n; i++) l.push(r(1000000) * 1048576 - 7); return l; }
function large_holes(n) { const l = new Array(n); for (let i = 0; i < n; i++) if (r(4)) l[i] = r(1000000) * 1048576 - 7; return l; }
function large_step(l, what) {
  const n = l.length, i = r(n + 3) - 1, j = r(n + 4) - 2;
  switch (what) {
    case 0: return large_text(l.slice(i, j)); case 1: return large_text(l.splice(i, r(4), r(1000000) * 1048576 - 7)); case 2: return large_text(l.splice(i, r(4), r(1000000) * 1048576 - 7, r(1000000) * 1048576 - 7, r(1000000) * 1048576 - 7)); case 3: return large_text(l.splice(i));
    case 4: return large_text(l.concat(large_new(r(6)), r(1000000) * 1048576 - 7, l)); case 5: return large_text(l.concat(large_new(r(40)))); case 6: return large_text(l.reverse()); case 7: return large_text(l.toReversed());
    case 8: return large_text(l.fill(r(1000000) * 1048576 - 7, i, j)); case 9: return large_text(l.copyWithin(i, j, j + r(9))); case 10: if (!n) return "0"; return large_text(l.with(r(n), r(1000000) * 1048576 - 7)); case 11: return large_text(l.toSpliced(i, r(3), r(1000000) * 1048576 - 7, r(1000000) * 1048576 - 7));
    case 12: return large_text(l.toSorted((a, b) => b - a)); case 13: return large_text(l.sort((a, b) => b - a)); case 14: return large_text(l.toSorted()); case 15: return large_text(l.sort());
    case 16: { const x = n ? l[r(n)] : r(1000000) * 1048576 - 7; return l.indexOf(x) + " " + l.lastIndexOf(x) + " " + l.includes(x) + " " + l.indexOf(x, i) + " " + l.lastIndexOf(x, j) + " " + l.includes(x, i); }
    case 17: { const x = r(1000000) * 1048576 - 7; return l.indexOf(x) + " " + l.lastIndexOf(x) + " " + l.includes(x); }
    case 18: return large_text(l.map((x) => x)); case 19: return large_text(l.filter((x, i) => i % 3 !== 1)); case 20: return large_text(l.flatMap((x, i) => i & 1 ? [x, x] : [])); case 21: return large_text([l, large_new(3), l].flat());
    case 22: return l.push(r(1000000) * 1048576 - 7, r(1000000) * 1048576 - 7) + ""; case 23: return l.unshift(r(1000000) * 1048576 - 7) + ""; case 24: return l.unshift(r(1000000) * 1048576 - 7, r(1000000) * 1048576 - 7, r(1000000) * 1048576 - 7) + ""; case 25: { if (!n) return "-"; const x = l.shift(); return x === undefined ? "u" : String(x); }
    case 26: { if (!n) return "-"; const x = l.pop(); return x === undefined ? "u" : String(x); } case 27: return l.join("+") + String(l); case 28: { const x = l.at(i - 1); return x === undefined ? "u" : String(x); }
    case 29: { let s = ""; for (const [i, x] of l.entries()) s += i + ":" + (x === undefined ? "u" : x); return s; } case 30: return large_text(Array.from(l)) + large_text(Array.from(l, (x) => x));
    case 31: return l.findIndex((x, i) => i === 3) + " " + l.findLastIndex((x, i) => i < 5) + l.some((x) => x === null) + l.every((x) => x !== null); case 32: { let s = 0; l.forEach((x, i, all) => { s += i; if (i === 2 && all.length < 30) all.push(r(1000000) * 1048576 - 7); }); return s + ""; }
    case 33: return l.reduce((a, x, i) => a + i + (x), "") + l.reduceRight((a, x, i) => a + i, ""); case 34: { let c = 0; l.sort((a, b) => { if (++c === 5) l.push(r(1000000) * 1048576 - 7); return 0; }); return large_text(l); }
    case 35: { let c = 0; l.sort((a, b) => { if (++c === 5) l.length = 2; return 0; }); return large_text(l); } case 36: return large_text([...l, ...l]); case 37: { l.length = r(n + 1); return ""; } case 38: return large_text(l.flat()); default: return large_text(Array.of(r(1000000) * 1048576 - 7, r(1000000) * 1048576 - 7));
  }
}
for (let round = 0; round < 40; round++) {
  const plain = large_new(r(3) ? r(12) : r(90)); let l = plain;
  for (let step = 0; step < 25; step++) { const what = r(40), s = what + " " + large_step(l, what) + "|" + large_text(l); mix(s); if (l.length > 300) l.length = 5; }
  if (round % 8 === 7) console.log("large", round, sum);
}
for (let round = 0; round < 30; round++) { const l = large_holes(r(12)); let s = ""; for (const what of [0, 4, 7, 10, 11, 14, 16, 18, 19, 21, 27, 28, 9, 6, 1, 25, 23, 26, 38]) { try { s = what + " " + large_step(l, what) + "|" + large_text(l); } catch (e) { s = e.name; } mix(s); } if (round % 10 === 9) console.log("large with holes", round, sum); }

// ---- halves
const halves_text = (l) => { let s = l.length + ":"; for (let i = 0; i < l.length; i++) { if (!(i in l)) { s += "_,"; continue; } const x = l[i]; s += (x) + ","; } return s; };
function halves_new(n) { const l = []; for (let i = 0; i < n; i++) l.push(r(1000) / 8 - 3); return l; }
function halves_holes(n) { const l = new Array(n); for (let i = 0; i < n; i++) if (r(4)) l[i] = r(1000) / 8 - 3; return l; }
function halves_step(l, what) {
  const n = l.length, i = r(n + 3) - 1, j = r(n + 4) - 2;
  switch (what) {
    case 0: return halves_text(l.slice(i, j)); case 1: return halves_text(l.splice(i, r(4), r(1000) / 8 - 3)); case 2: return halves_text(l.splice(i, r(4), r(1000) / 8 - 3, r(1000) / 8 - 3, r(1000) / 8 - 3)); case 3: return halves_text(l.splice(i));
    case 4: return halves_text(l.concat(halves_new(r(6)), r(1000) / 8 - 3, l)); case 5: return halves_text(l.concat(halves_new(r(40)))); case 6: return halves_text(l.reverse()); case 7: return halves_text(l.toReversed());
    case 8: return halves_text(l.fill(r(1000) / 8 - 3, i, j)); case 9: return halves_text(l.copyWithin(i, j, j + r(9))); case 10: if (!n) return "0"; return halves_text(l.with(r(n), r(1000) / 8 - 3)); case 11: return halves_text(l.toSpliced(i, r(3), r(1000) / 8 - 3, r(1000) / 8 - 3));
    case 12: return halves_text(l.toSorted((a, b) => a - b)); case 13: return halves_text(l.sort((a, b) => a - b)); case 14: return halves_text(l.toSorted()); case 15: return halves_text(l.sort());
    case 16: { const x = n ? l[r(n)] : r(1000) / 8 - 3; return l.indexOf(x) + " " + l.lastIndexOf(x) + " " + l.includes(x) + " " + l.indexOf(x, i) + " " + l.lastIndexOf(x, j) + " " + l.includes(x, i); }
    case 17: { const x = r(1000) / 8 - 3; return l.indexOf(x) + " " + l.lastIndexOf(x) + " " + l.includes(x); }
    case 18: return halves_text(l.map((x) => x / 2)); case 19: return halves_text(l.filter((x, i) => i % 3 !== 1)); case 20: return halves_text(l.flatMap((x, i) => i & 1 ? [x, x] : [])); case 21: return halves_text([l, halves_new(3), l].flat());
    case 22: return l.push(r(1000) / 8 - 3, r(1000) / 8 - 3) + ""; case 23: return l.unshift(r(1000) / 8 - 3) + ""; case 24: return l.unshift(r(1000) / 8 - 3, r(1000) / 8 - 3, r(1000) / 8 - 3) + ""; case 25: { if (!n) return "-"; const x = l.shift(); return x === undefined ? "u" : String(x); }
    case 26: { if (!n) return "-"; const x = l.pop(); return x === undefined ? "u" : String(x); } case 27: return l.join("+") + String(l); case 28: { const x = l.at(i - 1); return x === undefined ? "u" : String(x); }
    case 29: { let s = ""; for (const [i, x] of l.entries()) s += i + ":" + (x === undefined ? "u" : x); return s; } case 30: return halves_text(Array.from(l)) + halves_text(Array.from(l, (x) => x / 2));
    case 31: return l.findIndex((x, i) => i === 3) + " " + l.findLastIndex((x, i) => i < 5) + l.some((x) => x === null) + l.every((x) => x !== null); case 32: { let s = 0; l.forEach((x, i, all) => { s += i; if (i === 2 && all.length < 30) all.push(r(1000) / 8 - 3); }); return s + ""; }
    case 33: return l.reduce((a, x, i) => a + i + (x), "") + l.reduceRight((a, x, i) => a + i, ""); case 34: { let c = 0; l.sort((a, b) => { if (++c === 5) l.push(r(1000) / 8 - 3); return 0; }); return halves_text(l); }
    case 35: { let c = 0; l.sort((a, b) => { if (++c === 5) l.length = 2; return 0; }); return halves_text(l); } case 36: return halves_text([...l, ...l]); case 37: { l.length = r(n + 1); return ""; } case 38: return halves_text(l.flat()); default: return halves_text(Array.of(r(1000) / 8 - 3, r(1000) / 8 - 3));
  }
}
for (let round = 0; round < 40; round++) {
  const plain = halves_new(r(3) ? r(12) : r(90)); let l = plain;
  for (let step = 0; step < 25; step++) { const what = r(40), s = what + " " + halves_step(l, what) + "|" + halves_text(l); mix(s); if (l.length > 300) l.length = 5; }
  if (round % 8 === 7) console.log("halves", round, sum);
}
for (let round = 0; round < 30; round++) { const l = halves_holes(r(12)); let s = ""; for (const what of [0, 4, 7, 10, 11, 14, 16, 18, 19, 21, 27, 28, 9, 6, 1, 25, 23, 26, 38]) { try { s = what + " " + halves_step(l, what) + "|" + halves_text(l); } catch (e) { s = e.name; } mix(s); } if (round % 10 === 9) console.log("halves with holes", round, sum); }

// ---- bools
const bools_text = (l) => { let s = l.length + ":"; for (let i = 0; i < l.length; i++) { if (!(i in l)) { s += "_,"; continue; } const x = l[i]; s += (x) + ","; } return s; };
function bools_new(n) { const l = []; for (let i = 0; i < n; i++) l.push(r(2) === 1); return l; }
function bools_holes(n) { const l = new Array(n); for (let i = 0; i < n; i++) if (r(4)) l[i] = r(2) === 1; return l; }
function bools_step(l, what) {
  const n = l.length, i = r(n + 3) - 1, j = r(n + 4) - 2;
  switch (what) {
    case 0: return bools_text(l.slice(i, j)); case 1: return bools_text(l.splice(i, r(4), r(2) === 1)); case 2: return bools_text(l.splice(i, r(4), r(2) === 1, r(2) === 1, r(2) === 1)); case 3: return bools_text(l.splice(i));
    case 4: return bools_text(l.concat(bools_new(r(6)), r(2) === 1, l)); case 5: return bools_text(l.concat(bools_new(r(40)))); case 6: return bools_text(l.reverse()); case 7: return bools_text(l.toReversed());
    case 8: return bools_text(l.fill(r(2) === 1, i, j)); case 9: return bools_text(l.copyWithin(i, j, j + r(9))); case 10: if (!n) return "0"; return bools_text(l.with(r(n), r(2) === 1)); case 11: return bools_text(l.toSpliced(i, r(3), r(2) === 1, r(2) === 1));
    case 12: return bools_text(l.toSorted((a, b) => Number(a) - Number(b))); case 13: return bools_text(l.sort((a, b) => Number(a) - Number(b))); case 14: return bools_text(l.toSorted()); case 15: return bools_text(l.sort());
    case 16: { const x = n ? l[r(n)] : r(2) === 1; return l.indexOf(x) + " " + l.lastIndexOf(x) + " " + l.includes(x) + " " + l.indexOf(x, i) + " " + l.lastIndexOf(x, j) + " " + l.includes(x, i); }
    case 17: { const x = r(2) === 1; return l.indexOf(x) + " " + l.lastIndexOf(x) + " " + l.includes(x); }
    case 18: return bools_text(l.map((x) => !x)); case 19: return bools_text(l.filter((x, i) => i % 3 !== 1)); case 20: return bools_text(l.flatMap((x, i) => i & 1 ? [x, x] : [])); case 21: return bools_text([l, bools_new(3), l].flat());
    case 22: return l.push(r(2) === 1, r(2) === 1) + ""; case 23: return l.unshift(r(2) === 1) + ""; case 24: return l.unshift(r(2) === 1, r(2) === 1, r(2) === 1) + ""; case 25: { if (!n) return "-"; const x = l.shift(); return x === undefined ? "u" : String(x); }
    case 26: { if (!n) return "-"; const x = l.pop(); return x === undefined ? "u" : String(x); } case 27: return l.join("+") + String(l); case 28: { const x = l.at(i - 1); return x === undefined ? "u" : String(x); }
    case 29: { let s = ""; for (const [i, x] of l.entries()) s += i + ":" + (x === undefined ? "u" : x); return s; } case 30: return bools_text(Array.from(l)) + bools_text(Array.from(l, (x) => !x));
    case 31: return l.findIndex((x, i) => i === 3) + " " + l.findLastIndex((x, i) => i < 5) + l.some((x) => x === null) + l.every((x) => x !== null); case 32: { let s = 0; l.forEach((x, i, all) => { s += i; if (i === 2 && all.length < 30) all.push(r(2) === 1); }); return s + ""; }
    case 33: return l.reduce((a, x, i) => a + i + (x), "") + l.reduceRight((a, x, i) => a + i, ""); case 34: { let c = 0; l.sort((a, b) => { if (++c === 5) l.push(r(2) === 1); return 0; }); return bools_text(l); }
    case 35: { let c = 0; l.sort((a, b) => { if (++c === 5) l.length = 2; return 0; }); return bools_text(l); } case 36: return bools_text([...l, ...l]); case 37: { l.length = r(n + 1); return ""; } case 38: return bools_text(l.flat()); default: return bools_text(Array.of(r(2) === 1, r(2) === 1));
  }
}
for (let round = 0; round < 40; round++) {
  const plain = bools_new(r(3) ? r(12) : r(90)); let l = plain;
  for (let step = 0; step < 25; step++) { const what = r(40), s = what + " " + bools_step(l, what) + "|" + bools_text(l); mix(s); if (l.length > 300) l.length = 5; }
  if (round % 8 === 7) console.log("bools", round, sum);
}
for (let round = 0; round < 30; round++) { const l = bools_holes(r(12)); let s = ""; for (const what of [0, 4, 7, 10, 11, 14, 16, 18, 19, 21, 27, 28, 9, 6, 1, 25, 23, 26, 38]) { try { s = what + " " + bools_step(l, what) + "|" + bools_text(l); } catch (e) { s = e.name; } mix(s); } if (round % 10 === 9) console.log("bools with holes", round, sum); }

// ---- texts
const texts_text = (l) => { let s = l.length + ":"; for (let i = 0; i < l.length; i++) { if (!(i in l)) { s += "_,"; continue; } const x = l[i]; s += (x) + ","; } return s; };
function texts_new(n) { const l = []; for (let i = 0; i < n; i++) l.push('t' + r(40) + (r(5) ? '' : ' and more of it')); return l; }
function texts_holes(n) { const l = new Array(n); for (let i = 0; i < n; i++) if (r(4)) l[i] = 't' + r(40) + (r(5) ? '' : ' and more of it'); return l; }
function texts_step(l, what) {
  const n = l.length, i = r(n + 3) - 1, j = r(n + 4) - 2;
  switch (what) {
    case 0: return texts_text(l.slice(i, j)); case 1: return texts_text(l.splice(i, r(4), 't' + r(40) + (r(5) ? '' : ' and more of it'))); case 2: return texts_text(l.splice(i, r(4), 't' + r(40) + (r(5) ? '' : ' and more of it'), 't' + r(40) + (r(5) ? '' : ' and more of it'), 't' + r(40) + (r(5) ? '' : ' and more of it'))); case 3: return texts_text(l.splice(i));
    case 4: return texts_text(l.concat(texts_new(r(6)), 't' + r(40) + (r(5) ? '' : ' and more of it'), l)); case 5: return texts_text(l.concat(texts_new(r(40)))); case 6: return texts_text(l.reverse()); case 7: return texts_text(l.toReversed());
    case 8: return texts_text(l.fill('t' + r(40) + (r(5) ? '' : ' and more of it'), i, j)); case 9: return texts_text(l.copyWithin(i, j, j + r(9))); case 10: if (!n) return "0"; return texts_text(l.with(r(n), 't' + r(40) + (r(5) ? '' : ' and more of it'))); case 11: return texts_text(l.toSpliced(i, r(3), 't' + r(40) + (r(5) ? '' : ' and more of it'), 't' + r(40) + (r(5) ? '' : ' and more of it')));
    case 12: return texts_text(l.toSorted((a, b) => a < b ? -1 : a > b ? 1 : 0)); case 13: return texts_text(l.sort((a, b) => a < b ? -1 : a > b ? 1 : 0)); case 14: return texts_text(l.toSorted()); case 15: return texts_text(l.sort());
    case 16: { const x = n ? l[r(n)] : 't' + r(40) + (r(5) ? '' : ' and more of it'); return l.indexOf(x) + " " + l.lastIndexOf(x) + " " + l.includes(x) + " " + l.indexOf(x, i) + " " + l.lastIndexOf(x, j) + " " + l.includes(x, i); }
    case 17: { const x = 't' + r(40) + (r(5) ? '' : ' and more of it'); return l.indexOf(x) + " " + l.lastIndexOf(x) + " " + l.includes(x); }
    case 18: return texts_text(l.map((x) => x + '.')); case 19: return texts_text(l.filter((x, i) => i % 3 !== 1)); case 20: return texts_text(l.flatMap((x, i) => i & 1 ? [x, x] : [])); case 21: return texts_text([l, texts_new(3), l].flat());
    case 22: return l.push('t' + r(40) + (r(5) ? '' : ' and more of it'), 't' + r(40) + (r(5) ? '' : ' and more of it')) + ""; case 23: return l.unshift('t' + r(40) + (r(5) ? '' : ' and more of it')) + ""; case 24: return l.unshift('t' + r(40) + (r(5) ? '' : ' and more of it'), 't' + r(40) + (r(5) ? '' : ' and more of it'), 't' + r(40) + (r(5) ? '' : ' and more of it')) + ""; case 25: { if (!n) return "-"; const x = l.shift(); return x === undefined ? "u" : String(x); }
    case 26: { if (!n) return "-"; const x = l.pop(); return x === undefined ? "u" : String(x); } case 27: return l.join("+") + String(l); case 28: { const x = l.at(i - 1); return x === undefined ? "u" : String(x); }
    case 29: { let s = ""; for (const [i, x] of l.entries()) s += i + ":" + (x === undefined ? "u" : x); return s; } case 30: return texts_text(Array.from(l)) + texts_text(Array.from(l, (x) => x + '.'));
    case 31: return l.findIndex((x, i) => i === 3) + " " + l.findLastIndex((x, i) => i < 5) + l.some((x) => x === null) + l.every((x) => x !== null); case 32: { let s = 0; l.forEach((x, i, all) => { s += i; if (i === 2 && all.length < 30) all.push('t' + r(40) + (r(5) ? '' : ' and more of it')); }); return s + ""; }
    case 33: return l.reduce((a, x, i) => a + i + (x), "") + l.reduceRight((a, x, i) => a + i, ""); case 34: { let c = 0; l.sort((a, b) => { if (++c === 5) l.push('t' + r(40) + (r(5) ? '' : ' and more of it')); return 0; }); return texts_text(l); }
    case 35: { let c = 0; l.sort((a, b) => { if (++c === 5) l.length = 2; return 0; }); return texts_text(l); } case 36: return texts_text([...l, ...l]); case 37: { l.length = r(n + 1); return ""; } case 38: return texts_text(l.flat()); default: return texts_text(Array.of('t' + r(40) + (r(5) ? '' : ' and more of it'), 't' + r(40) + (r(5) ? '' : ' and more of it')));
  }
}
for (let round = 0; round < 40; round++) {
  const plain = texts_new(r(3) ? r(12) : r(90)); let l = plain;
  for (let step = 0; step < 25; step++) { const what = r(40), s = what + " " + texts_step(l, what) + "|" + texts_text(l); mix(s); if (l.length > 300) l.length = 5; }
  if (round % 8 === 7) console.log("texts", round, sum);
}
for (let round = 0; round < 30; round++) { const l = texts_holes(r(12)); let s = ""; for (const what of [0, 4, 7, 10, 11, 14, 16, 18, 19, 21, 27, 28, 9, 6, 1, 25, 23, 26, 38]) { try { s = what + " " + texts_step(l, what) + "|" + texts_text(l); } catch (e) { s = e.name; } mix(s); } if (round % 10 === 9) console.log("texts with holes", round, sum); }

// ---- things
const things_text = (l) => { let s = l.length + ":"; for (let i = 0; i < l.length; i++) { if (!(i in l)) { s += "_,"; continue; } const x = l[i]; s += (x.a + x.b) + ","; } return s; };
function things_new(n) { const l = []; for (let i = 0; i < n; i++) l.push(new Thing(r(10), 'n' + r(9))); return l; }
function things_holes(n) { const l = new Array(n); for (let i = 0; i < n; i++) if (r(4)) l[i] = new Thing(r(10), 'n' + r(9)); return l; }
function things_step(l, what) {
  const n = l.length, i = r(n + 3) - 1, j = r(n + 4) - 2;
  switch (what) {
    case 0: return things_text(l.slice(i, j)); case 1: return things_text(l.splice(i, r(4), new Thing(r(10), 'n' + r(9)))); case 2: return things_text(l.splice(i, r(4), new Thing(r(10), 'n' + r(9)), new Thing(r(10), 'n' + r(9)), new Thing(r(10), 'n' + r(9)))); case 3: return things_text(l.splice(i));
    case 4: return things_text(l.concat(things_new(r(6)), new Thing(r(10), 'n' + r(9)), l)); case 5: return things_text(l.concat(things_new(r(40)))); case 6: return things_text(l.reverse()); case 7: return things_text(l.toReversed());
    case 8: return things_text(l.fill(new Thing(r(10), 'n' + r(9)), i, j)); case 9: return things_text(l.copyWithin(i, j, j + r(9))); case 10: if (!n) return "0"; return things_text(l.with(r(n), new Thing(r(10), 'n' + r(9)))); case 11: return things_text(l.toSpliced(i, r(3), new Thing(r(10), 'n' + r(9)), new Thing(r(10), 'n' + r(9))));
    case 12: return things_text(l.toSorted((a, b) => a.a - b.a)); case 13: return things_text(l.sort((a, b) => a.a - b.a)); case 14: return things_text(l.toSorted()); case 15: return things_text(l.sort());
    case 16: { const x = n ? l[r(n)] : new Thing(r(10), 'n' + r(9)); return l.indexOf(x) + " " + l.lastIndexOf(x) + " " + l.includes(x) + " " + l.indexOf(x, i) + " " + l.lastIndexOf(x, j) + " " + l.includes(x, i); }
    case 17: { const x = new Thing(r(10), 'n' + r(9)); return l.indexOf(x) + " " + l.lastIndexOf(x) + " " + l.includes(x); }
    case 18: return things_text(l.map((x) => new Thing(x.a + 1, x.b))); case 19: return things_text(l.filter((x, i) => i % 3 !== 1)); case 20: return things_text(l.flatMap((x, i) => i & 1 ? [x, x] : [])); case 21: return things_text([l, things_new(3), l].flat());
    case 22: return l.push(new Thing(r(10), 'n' + r(9)), new Thing(r(10), 'n' + r(9))) + ""; case 23: return l.unshift(new Thing(r(10), 'n' + r(9))) + ""; case 24: return l.unshift(new Thing(r(10), 'n' + r(9)), new Thing(r(10), 'n' + r(9)), new Thing(r(10), 'n' + r(9))) + ""; case 25: { if (!n) return "-"; const x = l.shift(); return x === undefined ? "u" : String(x.a + x.b); }
    case 26: { if (!n) return "-"; const x = l.pop(); return x === undefined ? "u" : String(x.a + x.b); } case 27: return l.join("+") + String(l); case 28: { const x = l.at(i - 1); return x === undefined ? "u" : String(x.a + x.b); }
    case 29: { let s = ""; for (const [i, x] of l.entries()) s += i + ":" + (x === undefined ? "u" : x.a + x.b); return s; } case 30: return things_text(Array.from(l)) + things_text(Array.from(l, (x) => new Thing(x.a + 1, x.b)));
    case 31: return l.findIndex((x, i) => i === 3) + " " + l.findLastIndex((x, i) => i < 5) + l.some((x) => x === null) + l.every((x) => x !== null); case 32: { let s = 0; l.forEach((x, i, all) => { s += i; if (i === 2 && all.length < 30) all.push(new Thing(r(10), 'n' + r(9))); }); return s + ""; }
    case 33: return l.reduce((a, x, i) => a + i + (x.a + x.b), "") + l.reduceRight((a, x, i) => a + i, ""); case 34: { let c = 0; l.sort((a, b) => { if (++c === 5) l.push(new Thing(r(10), 'n' + r(9))); return 0; }); return things_text(l); }
    case 35: { let c = 0; l.sort((a, b) => { if (++c === 5) l.length = 2; return 0; }); return things_text(l); } case 36: return things_text([...l, ...l]); case 37: { l.length = r(n + 1); return ""; } case 38: return things_text(l.flat()); default: return things_text(Array.of(new Thing(r(10), 'n' + r(9)), new Thing(r(10), 'n' + r(9))));
  }
}
for (let round = 0; round < 40; round++) {
  const plain = things_new(r(3) ? r(12) : r(90)); let l = plain;
  for (let step = 0; step < 25; step++) { const what = r(40), s = what + " " + things_step(l, what) + "|" + things_text(l); mix(s); if (l.length > 300) l.length = 5; }
  if (round % 8 === 7) console.log("things", round, sum);
}
for (let round = 0; round < 30; round++) { const l = things_holes(r(12)); let s = ""; for (const what of [0, 4, 7, 10, 11, 14, 16, 18, 19, 21, 27, 28, 9, 6, 1, 25, 23, 26, 38]) { try { s = what + " " + things_step(l, what) + "|" + things_text(l); } catch (e) { s = e.name; } mix(s); } if (round % 10 === 9) console.log("things with holes", round, sum); }

// ---- nulls
const nulls_text = (l) => { let s = l.length + ":"; for (let i = 0; i < l.length; i++) { if (!(i in l)) { s += "_,"; continue; } const x = l[i]; s += (x) + ","; } return s; };
function nulls_new(n) { const l = []; for (let i = 0; i < n; i++) l.push(r(4) ? r(50) : null); return l; }
function nulls_holes(n) { const l = new Array(n); for (let i = 0; i < n; i++) if (r(4)) l[i] = r(4) ? r(50) : null; return l; }
function nulls_step(l, what) {
  const n = l.length, i = r(n + 3) - 1, j = r(n + 4) - 2;
  switch (what) {
    case 0: return nulls_text(l.slice(i, j)); case 1: return nulls_text(l.splice(i, r(4), r(4) ? r(50) : null)); case 2: return nulls_text(l.splice(i, r(4), r(4) ? r(50) : null, r(4) ? r(50) : null, r(4) ? r(50) : null)); case 3: return nulls_text(l.splice(i));
    case 4: return nulls_text(l.concat(nulls_new(r(6)), r(4) ? r(50) : null, l)); case 5: return nulls_text(l.concat(nulls_new(r(40)))); case 6: return nulls_text(l.reverse()); case 7: return nulls_text(l.toReversed());
    case 8: return nulls_text(l.fill(r(4) ? r(50) : null, i, j)); case 9: return nulls_text(l.copyWithin(i, j, j + r(9))); case 10: if (!n) return "0"; return nulls_text(l.with(r(n), r(4) ? r(50) : null)); case 11: return nulls_text(l.toSpliced(i, r(3), r(4) ? r(50) : null, r(4) ? r(50) : null));
    case 12: return nulls_text(l.toSorted((a, b) => (a ?? 25) - (b ?? 25))); case 13: return nulls_text(l.sort((a, b) => (a ?? 25) - (b ?? 25))); case 14: return nulls_text(l.toSorted()); case 15: return nulls_text(l.sort());
    case 16: { const x = n ? l[r(n)] : r(4) ? r(50) : null; return l.indexOf(x) + " " + l.lastIndexOf(x) + " " + l.includes(x) + " " + l.indexOf(x, i) + " " + l.lastIndexOf(x, j) + " " + l.includes(x, i); }
    case 17: { const x = r(4) ? r(50) : null; return l.indexOf(x) + " " + l.lastIndexOf(x) + " " + l.includes(x); }
    case 18: return nulls_text(l.map((x) => x === null ? 1 : null)); case 19: return nulls_text(l.filter((x, i) => i % 3 !== 1)); case 20: return nulls_text(l.flatMap((x, i) => i & 1 ? [x, x] : [])); case 21: return nulls_text([l, nulls_new(3), l].flat());
    case 22: return l.push(r(4) ? r(50) : null, r(4) ? r(50) : null) + ""; case 23: return l.unshift(r(4) ? r(50) : null) + ""; case 24: return l.unshift(r(4) ? r(50) : null, r(4) ? r(50) : null, r(4) ? r(50) : null) + ""; case 25: { if (!n) return "-"; const x = l.shift(); return x === undefined ? "u" : String(x); }
    case 26: { if (!n) return "-"; const x = l.pop(); return x === undefined ? "u" : String(x); } case 27: return l.join("+") + String(l); case 28: { const x = l.at(i - 1); return x === undefined ? "u" : String(x); }
    case 29: { let s = ""; for (const [i, x] of l.entries()) s += i + ":" + (x === undefined ? "u" : x); return s; } case 30: return nulls_text(Array.from(l)) + nulls_text(Array.from(l, (x) => x === null ? 1 : null));
    case 31: return l.findIndex((x, i) => i === 3) + " " + l.findLastIndex((x, i) => i < 5) + l.some((x) => x === null) + l.every((x) => x !== null); case 32: { let s = 0; l.forEach((x, i, all) => { s += i; if (i === 2 && all.length < 30) all.push(r(4) ? r(50) : null); }); return s + ""; }
    case 33: return l.reduce((a, x, i) => a + i + (x), "") + l.reduceRight((a, x, i) => a + i, ""); case 34: { let c = 0; l.sort((a, b) => { if (++c === 5) l.push(r(4) ? r(50) : null); return 0; }); return nulls_text(l); }
    case 35: { let c = 0; l.sort((a, b) => { if (++c === 5) l.length = 2; return 0; }); return nulls_text(l); } case 36: return nulls_text([...l, ...l]); case 37: { l.length = r(n + 1); return ""; } case 38: return nulls_text(l.flat()); default: return nulls_text(Array.of(r(4) ? r(50) : null, r(4) ? r(50) : null));
  }
}
for (let round = 0; round < 40; round++) {
  const plain = nulls_new(r(3) ? r(12) : r(90)); let l = plain;
  for (let step = 0; step < 25; step++) { const what = r(40), s = what + " " + nulls_step(l, what) + "|" + nulls_text(l); mix(s); if (l.length > 300) l.length = 5; }
  if (round % 8 === 7) console.log("nulls", round, sum);
}
for (let round = 0; round < 30; round++) { const l = nulls_holes(r(12)); let s = ""; for (const what of [0, 4, 7, 10, 11, 14, 16, 18, 19, 21, 27, 28, 9, 6, 1, 25, 23, 26, 38]) { try { s = what + " " + nulls_step(l, what) + "|" + nulls_text(l); } catch (e) { s = e.name; } mix(s); } if (round % 10 === 9) console.log("nulls with holes", round, sum); }

// ---- undefs
const undefs_text = (l) => { let s = l.length + ":"; for (let i = 0; i < l.length; i++) { if (!(i in l)) { s += "_,"; continue; } const x = l[i]; s += (x) + ","; } return s; };
function undefs_new(n) { const l = []; for (let i = 0; i < n; i++) l.push(r(4) ? r(50) : undefined); return l; }
function undefs_holes(n) { const l = new Array(n); for (let i = 0; i < n; i++) if (r(4)) l[i] = r(4) ? r(50) : undefined; return l; }
function undefs_step(l, what) {
  const n = l.length, i = r(n + 3) - 1, j = r(n + 4) - 2;
  switch (what) {
    case 0: return undefs_text(l.slice(i, j)); case 1: return undefs_text(l.splice(i, r(4), r(4) ? r(50) : undefined)); case 2: return undefs_text(l.splice(i, r(4), r(4) ? r(50) : undefined, r(4) ? r(50) : undefined, r(4) ? r(50) : undefined)); case 3: return undefs_text(l.splice(i));
    case 4: return undefs_text(l.concat(undefs_new(r(6)), r(4) ? r(50) : undefined, l)); case 5: return undefs_text(l.concat(undefs_new(r(40)))); case 6: return undefs_text(l.reverse()); case 7: return undefs_text(l.toReversed());
    case 8: return undefs_text(l.fill(r(4) ? r(50) : undefined, i, j)); case 9: return undefs_text(l.copyWithin(i, j, j + r(9))); case 10: if (!n) return "0"; return undefs_text(l.with(r(n), r(4) ? r(50) : undefined)); case 11: return undefs_text(l.toSpliced(i, r(3), r(4) ? r(50) : undefined, r(4) ? r(50) : undefined));
    case 12: return undefs_text(l.toSorted((a, b) => a - b)); case 13: return undefs_text(l.sort((a, b) => a - b)); case 14: return undefs_text(l.toSorted()); case 15: return undefs_text(l.sort());
    case 16: { const x = n ? l[r(n)] : r(4) ? r(50) : undefined; return l.indexOf(x) + " " + l.lastIndexOf(x) + " " + l.includes(x) + " " + l.indexOf(x, i) + " " + l.lastIndexOf(x, j) + " " + l.includes(x, i); }
    case 17: { const x = r(4) ? r(50) : undefined; return l.indexOf(x) + " " + l.lastIndexOf(x) + " " + l.includes(x); }
    case 18: return undefs_text(l.map((x) => x === undefined ? 1 : undefined)); case 19: return undefs_text(l.filter((x, i) => i % 3 !== 1)); case 20: return undefs_text(l.flatMap((x, i) => i & 1 ? [x, x] : [])); case 21: return undefs_text([l, undefs_new(3), l].flat());
    case 22: return l.push(r(4) ? r(50) : undefined, r(4) ? r(50) : undefined) + ""; case 23: return l.unshift(r(4) ? r(50) : undefined) + ""; case 24: return l.unshift(r(4) ? r(50) : undefined, r(4) ? r(50) : undefined, r(4) ? r(50) : undefined) + ""; case 25: { if (!n) return "-"; const x = l.shift(); return x === undefined ? "u" : String(x); }
    case 26: { if (!n) return "-"; const x = l.pop(); return x === undefined ? "u" : String(x); } case 27: return l.join("+") + String(l); case 28: { const x = l.at(i - 1); return x === undefined ? "u" : String(x); }
    case 29: { let s = ""; for (const [i, x] of l.entries()) s += i + ":" + (x === undefined ? "u" : x); return s; } case 30: return undefs_text(Array.from(l)) + undefs_text(Array.from(l, (x) => x === undefined ? 1 : undefined));
    case 31: return l.findIndex((x, i) => i === 3) + " " + l.findLastIndex((x, i) => i < 5) + l.some((x) => x === null) + l.every((x) => x !== null); case 32: { let s = 0; l.forEach((x, i, all) => { s += i; if (i === 2 && all.length < 30) all.push(r(4) ? r(50) : undefined); }); return s + ""; }
    case 33: return l.reduce((a, x, i) => a + i + (x), "") + l.reduceRight((a, x, i) => a + i, ""); case 34: { let c = 0; l.sort((a, b) => { if (++c === 5) l.push(r(4) ? r(50) : undefined); return 0; }); return undefs_text(l); }
    case 35: { let c = 0; l.sort((a, b) => { if (++c === 5) l.length = 2; return 0; }); return undefs_text(l); } case 36: return undefs_text([...l, ...l]); case 37: { l.length = r(n + 1); return ""; } case 38: return undefs_text(l.flat()); default: return undefs_text(Array.of(r(4) ? r(50) : undefined, r(4) ? r(50) : undefined));
  }
}
for (let round = 0; round < 40; round++) {
  const plain = undefs_new(r(3) ? r(12) : r(90)); let l = plain;
  for (let step = 0; step < 25; step++) { const what = r(40), s = what + " " + undefs_step(l, what) + "|" + undefs_text(l); mix(s); if (l.length > 300) l.length = 5; }
  if (round % 8 === 7) console.log("undefs", round, sum);
}
for (let round = 0; round < 30; round++) { const l = undefs_holes(r(12)); let s = ""; for (const what of [0, 4, 7, 10, 11, 14, 16, 18, 19, 21, 27, 28, 9, 6, 1, 25, 23, 26, 38]) { try { s = what + " " + undefs_step(l, what) + "|" + undefs_text(l); } catch (e) { s = e.name; } mix(s); } if (round % 10 === 9) console.log("undefs with holes", round, sum); }

// ---- maybes
const maybes_text = (l) => { let s = l.length + ":"; for (let i = 0; i < l.length; i++) { if (!(i in l)) { s += "_,"; continue; } const x = l[i]; s += (x) + ","; } return s; };
function maybes_new(n) { const l = []; for (let i = 0; i < n; i++) l.push(r(4) ? r(50) / 4 : undefined); return l; }
function maybes_holes(n) { const l = new Array(n); for (let i = 0; i < n; i++) if (r(4)) l[i] = r(4) ? r(50) / 4 : undefined; return l; }
function maybes_step(l, what) {
  const n = l.length, i = r(n + 3) - 1, j = r(n + 4) - 2;
  switch (what) {
    case 0: return maybes_text(l.slice(i, j)); case 1: return maybes_text(l.splice(i, r(4), r(4) ? r(50) / 4 : undefined)); case 2: return maybes_text(l.splice(i, r(4), r(4) ? r(50) / 4 : undefined, r(4) ? r(50) / 4 : undefined, r(4) ? r(50) / 4 : undefined)); case 3: return maybes_text(l.splice(i));
    case 4: return maybes_text(l.concat(maybes_new(r(6)), r(4) ? r(50) / 4 : undefined, l)); case 5: return maybes_text(l.concat(maybes_new(r(40)))); case 6: return maybes_text(l.reverse()); case 7: return maybes_text(l.toReversed());
    case 8: return maybes_text(l.fill(r(4) ? r(50) / 4 : undefined, i, j)); case 9: return maybes_text(l.copyWithin(i, j, j + r(9))); case 10: if (!n) return "0"; return maybes_text(l.with(r(n), r(4) ? r(50) / 4 : undefined)); case 11: return maybes_text(l.toSpliced(i, r(3), r(4) ? r(50) / 4 : undefined, r(4) ? r(50) / 4 : undefined));
    case 12: return maybes_text(l.toSorted((a, b) => b - a)); case 13: return maybes_text(l.sort((a, b) => b - a)); case 14: return maybes_text(l.toSorted()); case 15: return maybes_text(l.sort());
    case 16: { const x = n ? l[r(n)] : r(4) ? r(50) / 4 : undefined; return l.indexOf(x) + " " + l.lastIndexOf(x) + " " + l.includes(x) + " " + l.indexOf(x, i) + " " + l.lastIndexOf(x, j) + " " + l.includes(x, i); }
    case 17: { const x = r(4) ? r(50) / 4 : undefined; return l.indexOf(x) + " " + l.lastIndexOf(x) + " " + l.includes(x); }
    case 18: return maybes_text(l.map((x) => x === undefined ? 0.5 : undefined)); case 19: return maybes_text(l.filter((x, i) => i % 3 !== 1)); case 20: return maybes_text(l.flatMap((x, i) => i & 1 ? [x, x] : [])); case 21: return maybes_text([l, maybes_new(3), l].flat());
    case 22: return l.push(r(4) ? r(50) / 4 : undefined, r(4) ? r(50) / 4 : undefined) + ""; case 23: return l.unshift(r(4) ? r(50) / 4 : undefined) + ""; case 24: return l.unshift(r(4) ? r(50) / 4 : undefined, r(4) ? r(50) / 4 : undefined, r(4) ? r(50) / 4 : undefined) + ""; case 25: { if (!n) return "-"; const x = l.shift(); return x === undefined ? "u" : String(x); }
    case 26: { if (!n) return "-"; const x = l.pop(); return x === undefined ? "u" : String(x); } case 27: return l.join("+") + String(l); case 28: { const x = l.at(i - 1); return x === undefined ? "u" : String(x); }
    case 29: { let s = ""; for (const [i, x] of l.entries()) s += i + ":" + (x === undefined ? "u" : x); return s; } case 30: return maybes_text(Array.from(l)) + maybes_text(Array.from(l, (x) => x === undefined ? 0.5 : undefined));
    case 31: return l.findIndex((x, i) => i === 3) + " " + l.findLastIndex((x, i) => i < 5) + l.some((x) => x === null) + l.every((x) => x !== null); case 32: { let s = 0; l.forEach((x, i, all) => { s += i; if (i === 2 && all.length < 30) all.push(r(4) ? r(50) / 4 : undefined); }); return s + ""; }
    case 33: return l.reduce((a, x, i) => a + i + (x), "") + l.reduceRight((a, x, i) => a + i, ""); case 34: { let c = 0; l.sort((a, b) => { if (++c === 5) l.push(r(4) ? r(50) / 4 : undefined); return 0; }); return maybes_text(l); }
    case 35: { let c = 0; l.sort((a, b) => { if (++c === 5) l.length = 2; return 0; }); return maybes_text(l); } case 36: return maybes_text([...l, ...l]); case 37: { l.length = r(n + 1); return ""; } case 38: return maybes_text(l.flat()); default: return maybes_text(Array.of(r(4) ? r(50) / 4 : undefined, r(4) ? r(50) / 4 : undefined));
  }
}
for (let round = 0; round < 40; round++) {
  const plain = maybes_new(r(3) ? r(12) : r(90)); let l = plain;
  for (let step = 0; step < 25; step++) { const what = r(40), s = what + " " + maybes_step(l, what) + "|" + maybes_text(l); mix(s); if (l.length > 300) l.length = 5; }
  if (round % 8 === 7) console.log("maybes", round, sum);
}
for (let round = 0; round < 30; round++) { const l = maybes_holes(r(12)); let s = ""; for (const what of [0, 4, 7, 10, 11, 14, 16, 18, 19, 21, 27, 28, 9, 6, 1, 25, 23, 26, 38]) { try { s = what + " " + maybes_step(l, what) + "|" + maybes_text(l); } catch (e) { s = e.name; } mix(s); } if (round % 10 === 9) console.log("maybes with holes", round, sum); }

// ---- lists
const lists_text = (l) => { let s = l.length + ":"; for (let i = 0; i < l.length; i++) { if (!(i in l)) { s += "_,"; continue; } const x = l[i]; s += (Array.isArray(x) ? x.join('') : x) + ","; } return s; };
function lists_new(n) { const l = []; for (let i = 0; i < n; i++) l.push([r(5), r(5)]); return l; }
function lists_holes(n) { const l = new Array(n); for (let i = 0; i < n; i++) if (r(4)) l[i] = [r(5), r(5)]; return l; }
function lists_step(l, what) {
  const n = l.length, i = r(n + 3) - 1, j = r(n + 4) - 2;
  switch (what) {
    case 0: return lists_text(l.slice(i, j)); case 1: return lists_text(l.splice(i, r(4), [r(5), r(5)])); case 2: return lists_text(l.splice(i, r(4), [r(5), r(5)], [r(5), r(5)], [r(5), r(5)])); case 3: return lists_text(l.splice(i));
    case 4: return lists_text(l.concat(lists_new(r(6)), [r(5), r(5)], l)); case 5: return lists_text(l.concat(lists_new(r(40)))); case 6: return lists_text(l.reverse()); case 7: return lists_text(l.toReversed());
    case 8: return lists_text(l.fill([r(5), r(5)], i, j)); case 9: return lists_text(l.copyWithin(i, j, j + r(9))); case 10: if (!n) return "0"; return lists_text(l.with(r(n), [r(5), r(5)])); case 11: return lists_text(l.toSpliced(i, r(3), [r(5), r(5)], [r(5), r(5)]));
    case 12: return lists_text(l.toSorted((a, b) => a[0] - b[0])); case 13: return lists_text(l.sort((a, b) => a[0] - b[0])); case 14: return lists_text(l.toSorted()); case 15: return lists_text(l.sort());
    case 16: { const x = n ? l[r(n)] : [r(5), r(5)]; return l.indexOf(x) + " " + l.lastIndexOf(x) + " " + l.includes(x) + " " + l.indexOf(x, i) + " " + l.lastIndexOf(x, j) + " " + l.includes(x, i); }
    case 17: { const x = [r(5), r(5)]; return l.indexOf(x) + " " + l.lastIndexOf(x) + " " + l.includes(x); }
    case 18: return lists_text(l.map((x) => Array.isArray(x) ? [x[1], x[0]] : [x])); case 19: return lists_text(l.filter((x, i) => i % 3 !== 1)); case 20: return lists_text(l.flatMap((x, i) => i & 1 ? [x, x] : [])); case 21: return lists_text([l, lists_new(3), l].flat());
    case 22: return l.push([r(5), r(5)], [r(5), r(5)]) + ""; case 23: return l.unshift([r(5), r(5)]) + ""; case 24: return l.unshift([r(5), r(5)], [r(5), r(5)], [r(5), r(5)]) + ""; case 25: { if (!n) return "-"; const x = l.shift(); return x === undefined ? "u" : String(Array.isArray(x) ? x.join('') : x); }
    case 26: { if (!n) return "-"; const x = l.pop(); return x === undefined ? "u" : String(Array.isArray(x) ? x.join('') : x); } case 27: return l.join("+") + String(l); case 28: { const x = l.at(i - 1); return x === undefined ? "u" : String(Array.isArray(x) ? x.join('') : x); }
    case 29: { let s = ""; for (const [i, x] of l.entries()) s += i + ":" + (x === undefined ? "u" : Array.isArray(x) ? x.join('') : x); return s; } case 30: return lists_text(Array.from(l)) + lists_text(Array.from(l, (x) => Array.isArray(x) ? [x[1], x[0]] : [x]));
    case 31: return l.findIndex((x, i) => i === 3) + " " + l.findLastIndex((x, i) => i < 5) + l.some((x) => x === null) + l.every((x) => x !== null); case 32: { let s = 0; l.forEach((x, i, all) => { s += i; if (i === 2 && all.length < 30) all.push([r(5), r(5)]); }); return s + ""; }
    case 33: return l.reduce((a, x, i) => a + i + (Array.isArray(x) ? x.join('') : x), "") + l.reduceRight((a, x, i) => a + i, ""); case 34: { let c = 0; l.sort((a, b) => { if (++c === 5) l.push([r(5), r(5)]); return 0; }); return lists_text(l); }
    case 35: { let c = 0; l.sort((a, b) => { if (++c === 5) l.length = 2; return 0; }); return lists_text(l); } case 36: return lists_text([...l, ...l]); case 37: { l.length = r(n + 1); return ""; } case 38: return lists_text(l.flat()); default: return lists_text(Array.of([r(5), r(5)], [r(5), r(5)]));
  }
}
for (let round = 0; round < 40; round++) {
  const plain = lists_new(r(3) ? r(12) : r(90)); let l = plain;
  for (let step = 0; step < 25; step++) { const what = r(40), s = what + " " + lists_step(l, what) + "|" + lists_text(l); mix(s); if (l.length > 300) l.length = 5; }
  if (round % 8 === 7) console.log("lists", round, sum);
}
for (let round = 0; round < 30; round++) { const l = lists_holes(r(12)); let s = ""; for (const what of [0, 4, 7, 10, 11, 14, 16, 18, 19, 21, 27, 28, 9, 6, 1, 25, 23, 26, 38]) { try { s = what + " " + lists_step(l, what) + "|" + lists_text(l); } catch (e) { s = e.name; } mix(s); } if (round % 10 === 9) console.log("lists with holes", round, sum); }

// ---- either
const either_text = (l) => { let s = l.length + ":"; for (let i = 0; i < l.length; i++) { if (!(i in l)) { s += "_,"; continue; } const x = l[i]; s += (x ? x.a : 'none') + ","; } return s; };
function either_new(n) { const l = []; for (let i = 0; i < n; i++) l.push(r(3) ? new Thing(r(10), 'm') : null); return l; }
function either_holes(n) { const l = new Array(n); for (let i = 0; i < n; i++) if (r(4)) l[i] = r(3) ? new Thing(r(10), 'm') : null; return l; }
function either_step(l, what) {
  const n = l.length, i = r(n + 3) - 1, j = r(n + 4) - 2;
  switch (what) {
    case 0: return either_text(l.slice(i, j)); case 1: return either_text(l.splice(i, r(4), r(3) ? new Thing(r(10), 'm') : null)); case 2: return either_text(l.splice(i, r(4), r(3) ? new Thing(r(10), 'm') : null, r(3) ? new Thing(r(10), 'm') : null, r(3) ? new Thing(r(10), 'm') : null)); case 3: return either_text(l.splice(i));
    case 4: return either_text(l.concat(either_new(r(6)), r(3) ? new Thing(r(10), 'm') : null, l)); case 5: return either_text(l.concat(either_new(r(40)))); case 6: return either_text(l.reverse()); case 7: return either_text(l.toReversed());
    case 8: return either_text(l.fill(r(3) ? new Thing(r(10), 'm') : null, i, j)); case 9: return either_text(l.copyWithin(i, j, j + r(9))); case 10: if (!n) return "0"; return either_text(l.with(r(n), r(3) ? new Thing(r(10), 'm') : null)); case 11: return either_text(l.toSpliced(i, r(3), r(3) ? new Thing(r(10), 'm') : null, r(3) ? new Thing(r(10), 'm') : null));
    case 12: return either_text(l.toSorted((a, b) => (a ? a.a : 5) - (b ? b.a : 5))); case 13: return either_text(l.sort((a, b) => (a ? a.a : 5) - (b ? b.a : 5))); case 14: return either_text(l.toSorted()); case 15: return either_text(l.sort());
    case 16: { const x = n ? l[r(n)] : r(3) ? new Thing(r(10), 'm') : null; return l.indexOf(x) + " " + l.lastIndexOf(x) + " " + l.includes(x) + " " + l.indexOf(x, i) + " " + l.lastIndexOf(x, j) + " " + l.includes(x, i); }
    case 17: { const x = r(3) ? new Thing(r(10), 'm') : null; return l.indexOf(x) + " " + l.lastIndexOf(x) + " " + l.includes(x); }
    case 18: return either_text(l.map((x) => x)); case 19: return either_text(l.filter((x, i) => i % 3 !== 1)); case 20: return either_text(l.flatMap((x, i) => i & 1 ? [x, x] : [])); case 21: return either_text([l, either_new(3), l].flat());
    case 22: return l.push(r(3) ? new Thing(r(10), 'm') : null, r(3) ? new Thing(r(10), 'm') : null) + ""; case 23: return l.unshift(r(3) ? new Thing(r(10), 'm') : null) + ""; case 24: return l.unshift(r(3) ? new Thing(r(10), 'm') : null, r(3) ? new Thing(r(10), 'm') : null, r(3) ? new Thing(r(10), 'm') : null) + ""; case 25: { if (!n) return "-"; const x = l.shift(); return x === undefined ? "u" : String(x ? x.a : 'none'); }
    case 26: { if (!n) return "-"; const x = l.pop(); return x === undefined ? "u" : String(x ? x.a : 'none'); } case 27: return l.join("+") + String(l); case 28: { const x = l.at(i - 1); return x === undefined ? "u" : String(x ? x.a : 'none'); }
    case 29: { let s = ""; for (const [i, x] of l.entries()) s += i + ":" + (x === undefined ? "u" : x ? x.a : 'none'); return s; } case 30: return either_text(Array.from(l)) + either_text(Array.from(l, (x) => x));
    case 31: return l.findIndex((x, i) => i === 3) + " " + l.findLastIndex((x, i) => i < 5) + l.some((x) => x === null) + l.every((x) => x !== null); case 32: { let s = 0; l.forEach((x, i, all) => { s += i; if (i === 2 && all.length < 30) all.push(r(3) ? new Thing(r(10), 'm') : null); }); return s + ""; }
    case 33: return l.reduce((a, x, i) => a + i + (x ? x.a : 'none'), "") + l.reduceRight((a, x, i) => a + i, ""); case 34: { let c = 0; l.sort((a, b) => { if (++c === 5) l.push(r(3) ? new Thing(r(10), 'm') : null); return 0; }); return either_text(l); }
    case 35: { let c = 0; l.sort((a, b) => { if (++c === 5) l.length = 2; return 0; }); return either_text(l); } case 36: return either_text([...l, ...l]); case 37: { l.length = r(n + 1); return ""; } case 38: return either_text(l.flat()); default: return either_text(Array.of(r(3) ? new Thing(r(10), 'm') : null, r(3) ? new Thing(r(10), 'm') : null));
  }
}
for (let round = 0; round < 40; round++) {
  const plain = either_new(r(3) ? r(12) : r(90)); let l = plain;
  for (let step = 0; step < 25; step++) { const what = r(40), s = what + " " + either_step(l, what) + "|" + either_text(l); mix(s); if (l.length > 300) l.length = 5; }
  if (round % 8 === 7) console.log("either", round, sum);
}
for (let round = 0; round < 30; round++) { const l = either_holes(r(12)); let s = ""; for (const what of [0, 4, 7, 10, 11, 14, 16, 18, 19, 21, 27, 28, 9, 6, 1, 25, 23, 26, 38]) { try { s = what + " " + either_step(l, what) + "|" + either_text(l); } catch (e) { s = e.name; } mix(s); } if (round % 10 === 9) console.log("either with holes", round, sum); }
