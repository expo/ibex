// Differential test with small independent models to print the first failures,
// even if later calls would have hidden them in the checksum.
let seed = 0x98765432, sum = 0, failures = 0, test = 0;
function rnd(n) {
  seed = (Math.imul(seed, 1664525) + 1013904223) >>> 0;
  return (seed >>> 7) % n;
}
let alphabet = ["\x00", "a", "b", "$", "&", " ", "\x80", "ç", "ß", "\xff",
                "Ω", "東", "\ud801", "\udc12", "😀", "\udfff", "\u2029", "\ufeff"];
function randomText(n, lim) {
  let s = "";
  for (let i = 0; i < n; ++i) s += alphabet[rnd(lim)];
  return s;
}
const places = [undefined, NaN, -Infinity, Infinity, -1e30, 1e30, -1.4, -0.4, -0, 0, 0.3, 1.7, 2, 3, -4, 0x100000001];
const inserts = ["", "$", "$&", "$$", "$`", "$'", "$0", "$01", "$<x>", "a$$$&b", "$<$&>", "$1$2", "Ω", "\ud800", "\xff"];
let s = "", t = "", a, b;
function check(label, x, y) {
  if (!(x === y || (x !== x && y !== y)) && failures++ < 5)
    console.log("wrong", test, label, JSON.stringify([s, t, String(a), String(b), x, y]));
  let h = sum;
  if (typeof x === "string") {
    for (let i = 0; i < x.length; i++) h = (Math.imul(h, 33) + x.charCodeAt(i)) | 0;
    h ^= x.length;
  } else h ^= x === undefined ? 45678 : x !== x ? 23456 : +x;
  sum = Math.imul(h, 65599);
}
function integer(v) { return Math.trunc(v) || 0; }
function clamp(v) { return Math.max(0, Math.min(v, s.length)); }
function relative(v) { return clamp(v < 0 ? s.length + v : v); }
function take(i, end) { let r = ""; for (; i < end; i++) r += s[i]; return r; }
function matches(i) {
  if (i < 0 || i + t.length > s.length) return false;
  for (let j = 0; j < t.length; ++j) if (s[i + j] !== t[j]) return false;
  return true;
}
function pos(i, backwards) {
  if (backwards) {
    for (let j = Math.min(i, s.length - t.length); j >= 0; --j) if (matches(j)) return j;
  } else {
    for (let j = i; j + t.length <= s.length; ++j) if (matches(j)) return j;
  }
  return -1;
}
function replaceBy(w, all) {
  let out = "", i = 0;
  while (i <= s.length) {
    if (!matches(i)) {
      if (i < s.length) out += s[i];
      ++i;
      continue;
    }
    for (let j = 0; j < w.length; ++j) {
      if (w[j] !== "$") { out += w[j]; continue; }
      let c = w[j + 1];
      if (c === "$") out += "$";
      else if (c === "&") out += t;
      else if (c === "`") out += take(0, i);
      else if (c === "'") out += take(i + t.length, s.length);
      else { out += "$"; continue; }
      ++j;
    }
    i += t.length;
    if (!all) return out + take(i, s.length);
    if (t.length === 0) { if (i < s.length) out += s[i]; ++i; }
  }
  return out;
}
function cuts(limit) {
  let r = [], i = 0;
  while (r.length < limit) {
    if (t.length === 0) {
      if (i >= s.length) break;
      r.push(s[i++]);
    } else {
      let j = pos(i, false);
      r.push(take(i, j < 0 ? s.length : j));
      if (j < 0) break;
      i = j + t.length;
    }
  }
  return r.join("|");
}
for (test = 0; test < 30000; test++) {
  let limit = [3, 6, 10, 18][rnd(4)];
  s = randomText(test % 11 === 0 ? 0 : test % 7 === 0 ? 1 : rnd(24), limit);
  let n = s.length, start = rnd(n + 1);
  t = test % 9 === 0 ? s : test % 3 === 0 ? take(start, start + rnd(n - start + 1)) : randomText(rnd(5), limit);
  a = places[rnd(places.length)]; b = places[rnd(places.length)];
  let i = integer(a), j = b === undefined ? n : integer(b);
  let left = clamp(i), right = clamp(j);
  let first = pos(left, false), last = pos(a === undefined || a !== a ? n : left, true);
  check("indexOf", s.indexOf(t, a), first);
  check("lastIndexOf", s.lastIndexOf(t, a), last);
  check("includes", s.includes(t, a), first >= 0);
  check("startsWith", s.startsWith(t, a), matches(left));
  check("endsWith", s.endsWith(t, b), matches(right - t.length));
  check("slice", s.slice(a, b), take(relative(i), relative(j)));
  check("substr", s.substr(a, b), take(relative(i), Math.min(n, relative(i) + right)));
  check("substring", s.substring(a, b), take(Math.min(left, right), Math.max(left, right)));
  let at = i < 0 ? n + i : i;
  check("at", s.at(a), at >= 0 && at < n ? s[at] : undefined);
  check("charAt", s.charAt(a), i >= 0 && i < n ? s[i] : "");
  check("charCodeAt", s.charCodeAt(a), i >= 0 && i < n ? s[i].charCodeAt(0) : NaN);
  let u = s.charCodeAt(i), v = s.charCodeAt(i + 1);
  let pair = (u & 0xfc00) === 0xd800 && (v & 0xfc00) === 0xdc00;
  check("codePointAt", s.codePointAt(a), i < 0 || i >= n ? undefined : pair ? 65536 + (u - 55296) * 1024 + (v - 56320) : u);
  let w = inserts[rnd(inserts.length)] + inserts[rnd(inserts.length)];
  let p = test % (w.length + 1);
  w = w.slice(0, p) + "$" + w.slice(p);
  check("replace", s.replace(t, w), replaceBy(w, false));
  check("replaceAll", s.replaceAll(t, w), replaceBy(w, true));
  check("split", s.split(t, a).join("|"), cuts(a === undefined ? 4294967295 : a >>> 0));
  let size = rnd(30), fill = "";
  for (let k = 0; t.length && k < size - n; ++k) fill += t[k % t.length];
  check("padStart", s.padStart(size, t), fill + s);
  check("padEnd", s.padEnd(size, t), s + fill);
  if (test % 5000 === 4999) console.log(test + 1, sum, failures);
}
