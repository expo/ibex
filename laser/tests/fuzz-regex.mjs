// node tests/fuzz-regex.mjs SEED COUNT : writes a program with COUNT random regular expressions, each tried on many texts. What it prints has to be the same everywhere.
let seed = (+process.argv[2] || 1) >>> 0; const count = +process.argv[3] || 200;
const rnd = () => { seed = seed + 0x6D2B79F5 | 0; let t = Math.imul(seed ^ seed >>> 15, 1 | seed); t = t + Math.imul(t ^ t >>> 7, 61 | t) ^ t; return ((t ^ t >>> 14) >>> 0) / 4294967296; };
const n = k => Math.floor(rnd() * k), pick = l => l[n(l.length)], often = p => rnd() < p;
const CH = ['a', 'b', 'c', 'd', 'a', 'b', 'x', '1', '2', ' ', '-', '_', 'A', 'B', 'é', 'я', 'k', '\\n', '"', '\\u2028', 'ÿ', 'ſ'];
const WORDS = ['if', 'in', 'for', 'function', 'instanceof', 'else', 'new', 'null', 'a', 'ab', 'abc', 'abcabcabc', 'abcabcabd', 'constructor', 'continue', 'implements', 'interface-with-more-than-16', 'interface-with-more-than-17', 'é', ''];
let caps, u, depth, left; // `left`: how much more may go into this one
const cls = () => {
  if (often(0.25)) return pick(['\\w', '\\d', '\\s', '\\W', '\\D', '\\S', '.', '[^]', '[\\s\\S]', '[]']);
  let s = often(0.35) ? '[^' : '['; for (let i = 1 + n(3); i; i--) s += pick(['a', 'b', 'c', 'd', 'a-c', 'b-d', '0-9', 'a-z', 'A-Z', '\\w', '\\d', '\\s', 'x', '1', ' ', '\\-', '"', 'é', 'а-я', '\\u0100-\\uffff', '\\n', '_', 'à-ÿ']); return s + ']';
};
const atom = () => {
  const k = rnd();
  if (--left < 0 || k < 0.42 || depth > 2) return pick(CH);
  if (k < 0.62) return cls();
  if (k < 0.66) return u ? pick(['\\u{1F600}', '[\\u{1F600}-\\u{1F64F}x]', '\\p{L}', '[^a\\u{1F600}]', '\\ud83d']) : pick(['\\ud83d', '\\ude00', '[\\ud800-\\udbff]']);
  depth++; let s;
  if (k < 0.78) s = '(?:' + alt() + ')'; else if (k < 0.97) { const me = ++caps; s = '(' + alt() + ')'; if (often(0.12)) s += '\\' + me; } else s = caps && often(0.6) ? '\\' + (1 + n(caps)) : '(?:' + words() + ')';
  depth--; return s;
};
const look = () => { left -= 2; depth++; const s = pick(['(?=', '(?!', '(?=', '(?!', '(?<=', '(?<!']) + (often(0.55) ? pick([cls, () => pick(CH)])() : alt()) + ')'; depth--; return s; };
const words = () => { const l = []; for (let i = 2 + n(9); i; i--) l.push(pick(WORDS).replace('é', often(0.5) ? 'é' : 'e')); return l.join('|'); };
const term = () => {
  const k = rnd(); if (k < 0.07) return look(); if (k < 0.12) return pick(['\\b', '\\B', '^', '$']);
  let a = atom(); if (often(0.33)) { a += pick(['*', '+', '?', '*', '+', '?', '{2}', '{1,3}', '{2,}', '{0,2}', '{0}']); if (often(0.3)) a += '?'; } return a;
};
const seq = () => { let s = ''; for (let i = often(0.06) ? 0 : 1 + n(depth ? 3 : 4); i && left > -6; i--) s += term(); return s; };
const alt = () => { let k = often(0.55) ? 1 : 2 + n(4), l = []; const pre = often(0.4) ? seq() : ''; while (k--) l.push((often(0.5) ? pre.replace(/\(\?<?[=!]/g, '(?:').replace(/\((?!\?)/g, '(?:').replace(/\\[1-9]/g, 'a') : '') + seq()); return l.join('|'); };
const fresh = () => {
  for (;;) {
    caps = 0; depth = 0; left = 3 + n(9); const f = (often(0.2) ? 'i' : '') + (often(0.2) ? 'm' : '') + (often(0.15) ? 's' : '') + (often(0.25) ? 'u' : '') + (often(0.08) ? 'y' : often(0.3) ? 'g' : ''); u = f.includes('u');
    const k = rnd(), s = k < 0.08 ? '^(?:' + words() + ')$' : k < 0.12 ? '^(?:' + words() + ')\\b' : k < 0.16 ? '^(' + words() + ')$' : k < 0.2 ? '^' + words() + '$' : alt(); if (!s || s[0] === '*' || s.length > 160) continue;
    const e = s.replace(/^\//, '\\/'); try { new RegExp(e, f); } catch { continue; }
    return '/' + e + '/' + [...f].sort().join('');
  }
};
const text = () => { let s = ''; const w = often(0.3); for (let i = n(13); i; i--) s += pick(['a', 'b', 'c', 'd', 'a', 'b', 'ab', 'abc', 'x', '1', '2', ' ', '-', '_', 'A', 'B', 'é', 'k', '\n', '"', 'ÿ', '\r', 'à', ...(w ? ['я', '\u{1F600}', '\ud83d', '\ude00', '\u2028', 'ſ', 'K'] : [])]); return s; };
const R = [], S = [...WORDS, 'ifx', 'xif', 'abcabcab', 'a'.repeat(40) + 'b', 'ab'.repeat(20) + 'c 1', ' '.repeat(30) + 'x']; for (let i = 0; i < 30; i++) S.push(text());
// None that take for ever.
while (R.length < count) { const e = fresh(), k = e.lastIndexOf('/'), r = new RegExp(e.slice(1, k), e.slice(k + 1).replace('y', '')); let slow = false; for (const s of S) { const t = performance.now(); r.lastIndex = 0; r.exec(s); if (performance.now() - t > 3) { slow = true; break; } } if (!slow) R.push(e); }
console.log(`const R = [\n${R.join(',\n')}\n];
const S = ${JSON.stringify(S).replace(/[^ -~]/g, c => '\\u' + c.charCodeAt(0).toString(16).padStart(4, '0'))};
for (let i = 0, k = S.length; i < k; i++) if (i % 5 === 0) S.push(('\\u044f' + S[i]).slice(1));
let bad = 0;
for (let i = 0; i < R.length; i++) {
  const r = R[i]; let h = 0, l = '';
  // V8 also looks between the two halves of a character for nothing at all.
  const none = r.unicode && S.some(s => { r.lastIndex = 0; const m = r.exec(s); return m !== null && m[0] === ''; });
  for (const s of S) {
    if (none && /[\\ud800-\\udbff][\\udc00-\\udfff]/.test(s)) continue;
    r.lastIndex = 0; const m = r.exec(s), at = r.lastIndex; r.lastIndex = 0; const t = r.test(s);
    if (t !== (m !== null)) bad++;
    const x = m ? m.index + ':' + at + ':' + JSON.stringify(m) : '-';
    for (let k = 0; k < x.length; k++) h = Math.imul(h, 31) + x.charCodeAt(k) | 0;
    r.lastIndex = 0; const y = s.replace(r, '<$&>') + '|' + s.replace(r, (a, b) => '[' + a.length + ']') + '|' + s.search(r) + '|' + s.split(r, 9).length;
    for (let k = 0; k < y.length; k++) h = Math.imul(h, 31) + y.charCodeAt(k) | 0;
    if (l.length < 60) l += m ? m.index + '+' + m[0].length + ' ' : '- ';
  }
  console.log(i, r.source.length, h, l);
}
console.log('bad', bad);`);
