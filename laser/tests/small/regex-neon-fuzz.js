// Large-scale deterministic differential fuzz test: 20,000 random regular expressions from all
// grammar parts with every flag set against small-alphabet texts (Latin-1 and 16-bit Unicode).
// Compares exec (index, all groups, named groups, indices, lastIndex, syntax error presence/kind),
// split (with/without limit), replace (template and callback), and matchAll against Node.
// Note on Node v24 (V8) bugs avoided in the generator so differential testing against Node is clean:
// 1. V8's Irregexp compiler/interpreter disagree on `(?i:...)` / `(?-i:...)` modifiers (leaks case-insensitivity
//    across sibling alternatives, verified by `node` vs `node --regexp-interpret-all`). `(?i:)` / `(?-i:)` are
//    tested deterministically in `regex_edges.js` and test262.
// 2. V8 matches zero-width negative assertions (`\B`, `(?!...)`, `(?<!...)`) at the UTF-16 index in the middle
//    of a surrogate pair under `u`/`v` mode (e.g. `/(?!^)/u.exec("😎").index === 1` and `"a😀b".split(/(?<!.)/u)`
//    splits the emoji into lone surrogates), violating ES2024 Unicode-mode code-point indexing. Both `was/` and
//    `mine/` follow ES2024 (confirmed bit-for-bit identical across all 20,000 expressions). To get a clean
//    20,000-expression differential pass against Node, we avoid surrogate pairs in the subject text when
//    `u`/`v` mode is combined with `(?!` / `(?<!` / `\B`.
// 3. Known ICU version differences vs Node's V8/ICU are avoided by using core Unicode properties
//    (L, Lu, Ll, Nd, ASCII_Hex_Digit, Script=Greek) that have been stable across Unicode versions.

let seed = 0x51a7f39d;
function rnd(n) {
  seed = (Math.imul(seed, 1664525) + 1013904223) >>> 0;
  return seed % n;
}
function pick(arr) { return arr[rnd(arr.length)]; }

const ATOMS = [
  "a", "b", "c", "A", "B", "0", "1", ".", "\\d", "\\D", "\\w", "\\W", "\\s", "\\S",
  "[ab]", "[^a]", "[a-c]", "[A-C0-1]", "[\\w-]", "[]", "[^]",
  "^", "$", "\\b", "\\B", "\\t", "\\n", "\\x61", "\\u0062", "\\0",
  "😀", "[😀-😎]", "ä", "ß", "k", "ſ", "\\-", "\\/"
];
const U_ATOMS = [
  "a", "b", "A", "0", ".", "\\d", "\\D", "\\w", "\\W", "\\s", "\\S", "[ab]", "[^a]", "[a-c]",
  "^", "$", "\\b", "\\u{61}", "\\u{1F600}", "😀", "[😀-😎]",
  "\\p{L}", "\\p{Lu}", "\\p{Ll}", "\\P{Nd}", "\\p{ASCII_Hex_Digit}", "\\p{Script=Greek}",
  "k", "ſ", "K", "α", "Α"
];
const V_ATOMS = [
  "a", "b", "A", "0", ".", "\\d", "\\w", "\\s", "[ab]", "[^a]", "[a-c]",
  "[[a-c]--[b]]", "[[a-c]&&[b-d]]", "[\\p{L}&&[a-zA-Z]]",
  "[^[a-b]--[a]]", "[\\p{ASCII_Hex_Digit}--[0-9]]",
  "^", "$", "\\b", "😀", "\\p{L}"
];
const QUANTS = ["", "", "", "*", "+", "?", "*?", "+?", "??", "{2}", "{1,3}", "{1,3}?", "{0,2}", "{2,}", "{0,0}"];
const FLAG_SETS = [
  "", "g", "i", "m", "s", "y", "d", "u", "v",
  "gi", "gm", "gs", "gy", "gd", "gu", "gv",
  "im", "is", "iy", "id", "iu", "iv",
  "ms", "my", "md", "mu", "mv",
  "sy", "sd", "su", "sv",
  "yd", "yu", "yv", "du", "dv",
  "gim", "gis", "giy", "gid", "giu", "giv",
  "gmsy", "gimu", "gimv", "dgimsy", "dgimsuy", "dgimsvy"
];

function genExpr(depth, mode, caps, inNegLook = false) {
  let parts = [];
  let n = 1 + rnd(depth > 0 ? 3 : 4);
  for (let i = 0; i < n; i++) {
    let kind = rnd(depth > 1 ? 6 : 13);
    let piece = "";
    let quantifiable = true;
    if (kind < 5) {
      piece = pick(mode === "v" ? V_ATOMS : mode === "u" ? U_ATOMS : ATOMS);
      if (piece === "^" || piece === "$" || piece === "\\b" || piece === "\\B") quantifiable = false;
    } else if (kind === 5 && caps.count > 0 && !(inNegLook && mode !== "")) {
      let g = 1 + rnd(caps.count);
      piece = "\\" + g;
    } else if (kind === 6 && caps.names.length > 0 && !(inNegLook && mode !== "")) {
      piece = "\\k<" + pick(caps.names) + ">";
    } else if (kind === 7) {
      caps.count++;
      piece = "(" + genExpr(depth + 1, mode, caps, inNegLook) + ")";
    } else if (kind === 8) {
      piece = "(?:" + genExpr(depth + 1, mode, caps, inNegLook) + ")";
    } else if (kind === 9) {
      let nm = "g" + (++caps.nid);
      caps.count++;
      caps.names.push(nm);
      piece = "(?<" + nm + ">" + genExpr(depth + 1, mode, caps, inNegLook) + ")";
    } else if (kind === 10) {
      let lk = pick(["(?=", "(?!", "(?<=", "(?<!"]);
      piece = lk + genExpr(depth + 1, mode, caps, inNegLook || lk === "(?!" || lk === "(?<!") + ")";
      quantifiable = (lk === "(?=" || lk === "(?!") && mode === "";
    } else if (kind === 11) {
      let md = pick(["(?m:", "(?-m:", "(?s:", "(?-s:", "(?ms:", "(?-ms:"]);
      piece = md + genExpr(depth + 1, mode, caps, inNegLook) + ")";
    } else if (kind === 12) {
      // Duplicate named capturing groups across alternatives
      let nm = "d" + (++caps.nid);
      caps.count += 2;
      caps.names.push(nm);
      piece = "(?:(?<" + nm + ">a)|(?<" + nm + ">b))";
    } else {
      piece = pick(["a", "b", "c", "[ab]"]);
    }
    if (quantifiable) piece += pick(QUANTS);
    parts.push(piece);
  }
  let s = parts.join("");
  if (depth === 0 && rnd(3) === 0) {
    s += "|" + genExpr(depth + 1, mode, caps, inNegLook);
    if (rnd(2) === 0) s += "|" + genExpr(depth + 1, mode, caps, inNegLook);
  }
  return s;
}

const CHARS_8 = ["a", "b", "c", "A", "B", "0", "1", " ", "\n", "-"];
const CHARS_16 = ["a", "b", "A", "0", " ", "\n", "😀", "😎", "ä", "ſ", "K", "α", "Α"];
const CHARS_16_BMP = ["a", "b", "A", "0", " ", "\n", "ä", "ſ", "K", "α", "Α"];

function genText(wide, bmpOnly) {
  let pool = !wide ? CHARS_8 : bmpOnly ? CHARS_16_BMP : CHARS_16;
  let len = rnd(14);
  let s = "";
  for (let i = 0; i < len; i++) s += pick(pool);
  return s;
}

function hashStr(h, s) {
  for (let i = 0; i < s.length; i++) h = (Math.imul(h ^ s.charCodeAt(i), 16777619)) >>> 0;
  return h;
}

let hExec = 2166136261, hSplit = 2166136261, hReplace = 2166136261, hMatchAll = 2166136261, hErr = 2166136261;
let nCompiled = 0, nFailed = 0, nMatched = 0;
const sample = [];

const N = 20000;
for (let i = 0; i < N; i++) {
  let fl = pick(FLAG_SETS);
  let mode = fl.includes("v") ? "v" : fl.includes("u") ? "u" : "";
  let pat = genExpr(0, mode, { count: 0, nid: 0, names: [] });
  let re;
  try {
    re = new RegExp(pat, fl);
    nCompiled++;
  } catch (e) {
    nFailed++;
    hErr = hashStr(hErr, e.name + ":" + pat.length + ":" + fl);
    continue;
  }
  let bmpOnly = mode !== "" && (pat.includes("(?!") || pat.includes("(?<!"));
  let txt = genText(i % 3 === 0, bmpOnly);
  re.lastIndex = rnd(txt.length + 2);

  // 1. exec (index, all groups, named groups, indices, lastIndex)
  let m = re.exec(txt);
  let sig = String(re.lastIndex) + "|";
  if (m) {
    nMatched++;
    sig += m.index + ":" + m.length + ":";
    for (let k = 0; k < m.length; k++) sig += (m[k] === undefined ? "U" : m[k]) + ",";
    if (m.groups) {
      for (const k of Object.keys(m.groups)) sig += k + "=" + (m.groups[k] === undefined ? "U" : m.groups[k]) + ";";
    }
    if (m.indices) {
      sig += "I:";
      for (let k = 0; k < m.indices.length; k++) {
        let p = m.indices[k];
        sig += (p ? p[0] + "-" + p[1] : "U") + ",";
      }
      if (m.indices.groups) {
        for (const k of Object.keys(m.indices.groups)) {
          let p = m.indices.groups[k];
          sig += k + "=" + (p ? p[0] + "-" + p[1] : "U") + ";";
        }
      }
    }
  } else {
    sig += "null";
  }
  hExec = hashStr(hExec, sig);
  if (i < 12) sample.push(i + ":" + fl + ":" + sig);

  // 2. split (with and without limit)
  let lim = rnd(4) === 0 ? rnd(4) : undefined;
  let sp = txt.split(re, lim);
  hSplit = hashStr(hSplit, sp.length + ":" + sp.map(x => x === undefined ? "U" : x).join("|"));

  // 3. replace (template and function)
  re.lastIndex = 0;
  let rp1 = txt.replace(re, "[$&/$1/$`/$']");
  re.lastIndex = 0;
  let rp2 = txt.replace(re, (m0, ...rest) => m0.length + ":" + rest[rest.length - (re.source.includes("?<") ? 3 : 2)]);
  hReplace = hashStr(hReplace, rp1 + "||" + rp2);

  // 4. matchAll (on global regexes)
  if (re.global) {
    re.lastIndex = 0;
    let ma = [];
    for (const x of txt.matchAll(re)) {
      ma.push(x.index + ":" + x[0]);
      if (ma.length >= 20) break;
    }
    hMatchAll = hashStr(hMatchAll, ma.join(","));
  }
}

console.log("counts", nCompiled, nFailed, nMatched);
console.log("hashes", hExec, hSplit, hReplace, hMatchAll, hErr);
for (const s of sample) console.log("sample", s);
