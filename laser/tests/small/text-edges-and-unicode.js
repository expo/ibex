// Thorough edge-case tests for String and String.prototype.
// Deterministic output, compared against Node in interpreter + compiled, normal + GC=2.

const check = (fn) => {
  try { return "OK:" + JSON.stringify(fn()); }
  catch (e) { return "ERR:" + e.name; }
};

const out = [];

// 1. String() and new String()
{
  out.push("S0:" + JSON.stringify(String()));
  out.push("S1:" + JSON.stringify(String(undefined)));
  out.push("S2:" + JSON.stringify(String(null)));
  out.push("S3:" + JSON.stringify(String(-0)));
  out.push("S4:" + JSON.stringify(String(Symbol("abc"))));
  out.push("S5:" + JSON.stringify(String(Symbol())));
  out.push("S6:" + JSON.stringify(String(Symbol(""))));
  // Hijack Symbol.prototype.toString: String(sym) must STILL use SymbolDescriptiveString!
  const origSymToStr = Symbol.prototype.toString;
  Symbol.prototype.toString = () => "HIJACKED";
  out.push("S7:" + JSON.stringify(String(Symbol("keep"))));
  Symbol.prototype.toString = origSymToStr;
  out.push("S8:" + check(() => new String(Symbol("x"))));
  out.push("S9:" + JSON.stringify(new String().valueOf()));
  out.push("S10:" + JSON.stringify(new String(undefined).valueOf()));
  out.push("S11:" + JSON.stringify(new String(123).toString()));
  out.push("S12:" + (new String("hi") instanceof String));
  out.push("S13:" + JSON.stringify(String.prototype.toString.call(String.prototype)));
  out.push("S14:" + check(() => String.prototype.toString.call(Object.create(String.prototype))));
  out.push("S15:" + check(() => String.prototype.valueOf.call(42)));
  out.push("S16:" + check(() => String.prototype.valueOf.call(null)));
  out.push("S17:" + check(() => String.prototype.valueOf.call(undefined)));
  out.push("S18:" + check(() => String.prototype.toString.call(new Number(1))));
}

// 2. String.fromCharCode and String.fromCodePoint
{
  out.push("FCC0:" + JSON.stringify(String.fromCharCode()));
  out.push("FCC1:" + JSON.stringify(String.fromCharCode(65)));
  out.push("FCC2:" + JSON.stringify(String.fromCharCode(0x10041, -1, NaN, Infinity, -Infinity, 65536, 0x100, 0xff)));
  // Long fromCharCode (> 64 args)
  const many = [];
  for (let i = 0; i < 100; i++) many.push(i + 32);
  out.push("FCC3:" + String.fromCharCode(...many).length + ":" + String.fromCharCode(...many).charCodeAt(99));
  many[50] = 0x20ac;
  out.push("FCC4:" + String.fromCharCode(...many).charCodeAt(50));
  out.push("FCC5:" + check(() => String.fromCharCode(Symbol("a"))));
  out.push("FCC6:" + check(() => String.fromCharCode(1n)));

  out.push("FCP0:" + JSON.stringify(String.fromCodePoint()));
  out.push("FCP1:" + JSON.stringify(String.fromCodePoint(0, -0, 65, 255, 256, 0xffff, 0x10000, 0x10ffff)));
  out.push("FCP2:" + check(() => String.fromCodePoint(-1)));
  out.push("FCP3:" + check(() => String.fromCodePoint(0x110000)));
  out.push("FCP4:" + check(() => String.fromCodePoint(1.5)));
  out.push("FCP5:" + check(() => String.fromCodePoint(NaN)));
  out.push("FCP6:" + check(() => String.fromCodePoint(Infinity)));
  out.push("FCP7:" + check(() => String.fromCodePoint(-Infinity)));
  out.push("FCP8:" + check(() => String.fromCodePoint(Symbol("a"))));
  const manyCp = [];
  for (let i = 0; i < 50; i++) manyCp.push(0x1f600 + i);
  out.push("FCP9:" + String.fromCodePoint(...manyCp).length + ":" + String.fromCodePoint(...manyCp).codePointAt(98));
}

// 3. String.raw
{
  out.push("RAW0:" + check(() => String.raw()));
  out.push("RAW1:" + check(() => String.raw(null)));
  out.push("RAW2:" + check(() => String.raw({ raw: null })));
  out.push("RAW3:" + JSON.stringify(String.raw({ raw: [] })));
  out.push("RAW4:" + JSON.stringify(String.raw({ raw: { length: -5 } })));
  out.push("RAW5:" + JSON.stringify(String.raw({ raw: { length: NaN } })));
  out.push("RAW6:" + JSON.stringify(String.raw({ raw: ["a"] }, { toString() { throw new Error("should not run"); } })));
  out.push("RAW7:" + JSON.stringify(String.raw({ raw: ["a", "b", "c"] }, 1)));
  out.push("RAW8:" + JSON.stringify(String.raw({ raw: ["a", "b"] }, 1, 2, 3)));
  out.push("RAW9:" + JSON.stringify(String.raw({ raw: [undefined, null] }, undefined)));
  out.push("RAW10:" + JSON.stringify(String.raw`x\n${1 + 2}\t${"Ω"}y`));
}

// 4. at, charAt, charCodeAt, codePointAt with NaN, -0, Infinity, fractions, surrogates
{
  const s = "a\u00e9\ud83d\ude00\ud800\udc00\udc00\ud800z";
  for (const idx of [undefined, NaN, -0, 0, 1, 1.9, -1, -1.9, -100, 100, Infinity, -Infinity, 2, 3, 4, 5, 6, 7, 8, 9]) {
    out.push("IDX:" + idx + ":" + JSON.stringify([s.at(idx), s.charAt(idx), s.charCodeAt(idx), s.codePointAt(idx)]));
  }
  out.push("AT_NULL:" + check(() => String.prototype.at.call(null, 0)));
  out.push("CA_UNDEF:" + check(() => String.prototype.charAt.call(undefined, 0)));
  out.push("CCA_SYM:" + check(() => String.prototype.charCodeAt.call(Symbol("x"), 0)));
}

// 5. slice, substring, substr boundary values
{
  const s = "abcdef";
  const vals = [undefined, NaN, -Infinity, -100, -6, -3, -1.9, -0, 0, 1.9, 3, 6, 100, Infinity];
  let h = 0;
  for (const a of vals) {
    for (const b of vals) {
      const r1 = s.slice(a, b);
      const r2 = s.substring(a, b);
      const r3 = s.substr(a, b);
      const comb = r1 + "|" + r2 + "|" + r3;
      for (let i = 0; i < comb.length; i++) h = (Math.imul(h, 31) + comb.charCodeAt(i)) | 0;
    }
  }
  out.push("SUB_HASH:" + h);
  out.push("SUB_BIG:" + JSON.stringify([s.substr(1, 1e20), s.substr(1, -1e20), s.substr(-1e20, 2), s.slice(-1e20, 1e20), s.substring(1e20, -1e20)]));
}

// 6. repeat, padStart, padEnd
{
  out.push("REP0:" + JSON.stringify(["abc".repeat(0), "abc".repeat(-0), "abc".repeat(-0.9), "abc".repeat(NaN), "abc".repeat(1), "abc".repeat(3), "a".repeat(40), "Ω".repeat(10), "".repeat(1e20)]));
  out.push("REP1:" + check(() => "a".repeat(-1)));
  out.push("REP2:" + check(() => "a".repeat(Infinity)));
  out.push("REP3:" + check(() => "".repeat(Infinity)));
  out.push("REP4:" + check(() => "a".repeat(1e12)));
  out.push("PAD0:" + JSON.stringify([
    "a".padStart(5), "a".padEnd(5),
    "a".padStart(5, undefined), "a".padEnd(5, undefined),
    "a".padStart(5, ""), "a".padEnd(5, ""),
    "a".padStart(1e12, ""), "a".padEnd(1e12, ""),
    "abc".padStart(2, { toString() { throw new Error("nope"); } }),
    "a".padStart(6, "1234"), "a".padEnd(6, "1234"),
    "a".padStart(4, "\ud83d\ude00"), "a".padEnd(4, "\ud83d\ude00"),
    "a".padStart(3, "x\u20ac"), // only 'x' is used (twice) -> must narrow to Latin-1!
    "a".padStart(4, "x\u20ac"), // 'x', '€', 'x' -> wide!
    "a".padStart(100, "0").length, "a".padEnd(100, "ab").length,
  ]));
  // Verify Latin-1 narrowing on padStart when wide char of fillString is truncated out:
  const narrowPad = "a".padStart(2, "x\u20ac");
  out.push("PAD_NARROW:" + (narrowPad === "xa") + ":" + narrowPad.length);
  out.push("PAD_ERR:" + check(() => "a".padStart(1e12, "x")));
}

// 7. trim, trimStart, trimEnd, trimLeft, trimRight across ALL 25 JS whitespace characters!
{
  const ws = [0x9, 0xa, 0xb, 0xc, 0xd, 0x20, 0xa0, 0x1680, 0x2000, 0x2001, 0x2002, 0x2003, 0x2004, 0x2005, 0x2006, 0x2007, 0x2008, 0x2009, 0x200a, 0x2028, 0x2029, 0x202f, 0x205f, 0x3000, 0xfeff];
  let ok = 0;
  for (const c of ws) {
    const ch = String.fromCharCode(c);
    if ((ch + "x" + ch).trim() === "x" && (ch + "x").trimStart() === "x" && ("x" + ch).trimEnd() === "x" && ch.trim() === "") ok++;
  }
  out.push("TRIM_WS:" + ok + "/" + ws.length);
  out.push("TRIM_ALIAS:" + (String.prototype.trimLeft === String.prototype.trimStart) + ":" + (String.prototype.trimRight === String.prototype.trimEnd));
  // Non-whitespace neighbors: 0x08, 0x0e, 0x1f, 0x85, 0x180e, 0x200b
  const nonWs = [0x00, 0x08, 0x0e, 0x1f, 0x85, 0x180e, 0x200b, 0x200c, 0x200d];
  let nonOk = 0;
  for (const c of nonWs) {
    const ch = String.fromCharCode(c);
    if (ch.trim() === ch) nonOk++;
  }
  out.push("TRIM_NONWS:" + nonOk + "/" + nonWs.length);
  // Wide whitespace around Latin-1 core must narrow back to Latin-1 and compare ===
  out.push("TRIM_NARROW:" + (("\u3000abc\ufeff").trim() === "abc"));
}

// 8. indexOf, lastIndexOf, includes, startsWith, endsWith + worst-case O(n) Two-Way check!
{
  out.push("RE_ERR1:" + check(() => "abc".includes(/a/)));
  out.push("RE_ERR2:" + check(() => "abc".startsWith(/a/)));
  out.push("RE_ERR3:" + check(() => "abc".endsWith(/a/)));
  // RegExp with [Symbol.match] = false IS allowed!
  const nonRe = /a/;
  nonRe[Symbol.match] = false;
  out.push("RE_ALLOW:" + "/a/".includes(nonRe) + ":" + "/a/".startsWith(nonRe) + ":" + "/a/".endsWith(nonRe));
  // Object with [Symbol.match] = true is rejected!
  out.push("RE_OBJ:" + check(() => "abc".includes({ [Symbol.match]: true })));

  // Worst-case Two-Way search (1,000,000 'a's + 'b' vs 1,000 'a's + 'b')
  const hay8 = "a".repeat(200000) + "b";
  const ndl8 = "a".repeat(1000) + "b";
  out.push("TW_FWD8:" + hay8.indexOf(ndl8) + ":" + hay8.indexOf("a".repeat(1000) + "c"));
  const hay8r = "b" + "a".repeat(200000);
  const ndl8r = "b" + "a".repeat(1000);
  out.push("TW_BWD8:" + hay8r.lastIndexOf(ndl8r) + ":" + hay8r.lastIndexOf("c" + "a".repeat(1000)));
  // Wide worst case
  const hay16 = "α".repeat(50000) + "β";
  const ndl16 = "α".repeat(500) + "β";
  out.push("TW_FWD16:" + hay16.indexOf(ndl16) + ":" + hay16.indexOf("α".repeat(500) + "γ"));
  const hay16r = "β" + "α".repeat(50000);
  const ndl16r = "β" + "α".repeat(500);
  out.push("TW_BWD16:" + hay16r.lastIndexOf(ndl16r) + ":" + hay16r.lastIndexOf("γ" + "α".repeat(500)));
  // Periodic needle (both periodic and non-periodic branches of Two-Way)
  const phay = "aba".repeat(30000) + "c";
  const pndl = "aba".repeat(300) + "c";
  out.push("TW_PER:" + phay.indexOf(pndl) + ":" + ("c" + "aba".repeat(30000)).lastIndexOf("c" + "aba".repeat(300)));
}

// 9. split, replace, replaceAll, match, matchAll, search — symbol dispatch & evaluation order!
{
  let log = [];
  const sObj = { toString() { log.push("S"); return "a-b-c"; } };
  const sepObj = { toString() { log.push("sep"); return "-"; } };
  const limObj = { valueOf() { log.push("lim"); return 0; } };
  out.push("SPLIT_ORD:" + JSON.stringify(String.prototype.split.call(sObj, sepObj, limObj)) + ":" + log.join(","));


  // replaceAll / matchAll non-global and null/undefined flags
  out.push("RA_NOG:" + check(() => "a".replaceAll(/a/, "b")));
  out.push("MA_NOG:" + check(() => "a".matchAll(/a/)));
  out.push("RA_NULLF:" + check(() => "a".replaceAll({ [Symbol.match]: true, flags: null }, "b")));
  out.push("MA_NULLF:" + check(() => "a".matchAll({ [Symbol.match]: true, flags: undefined })));
  out.push("RA_EMPTY:" + JSON.stringify(["ab".replaceAll("", "-"), "".replaceAll("", "-"), "a".replaceAll("", "[$`|$&|$']")]));
  out.push("R_NOHIT_TOSTR:" + check(() => "abc".replace("z", { toString() { throw new TypeError("hit"); } })));
  out.push("RA_NOHIT_TOSTR:" + check(() => "abc".replaceAll("z", { toString() { throw new TypeError("hit"); } })));

  // $ substitutions in every position
  out.push("SUB_PLAIN:" + "abc".replace("b", "$$|$&|$`|$'|$0|$1|$01|$<x>|$"));
  out.push("SUB_PLAIN_END:" + "abc".replace("b", "X$"));
  out.push("SUB_PLAIN_ALL:" + "aba".replaceAll("a", "[$`|$&|$'|$$|$1]"));
  out.push("SUB_RE_CAPS:" + "abcdefghijkl".replace(/(a)(b)(c)(d)(e)(f)(g)(h)(i)(j)(k)(l)/, "$0|$00|$01|$1|$10|$12|$13|$99|$09"));
  out.push("SUB_RE_1CAP:" + "ab".replace(/(a)/, "$0|$00|$01|$1|$10|$02|$2"));
  out.push("SUB_NAMED:" + "ab".replace(/(?<a>a)(?<b>x)?/, "[$<a>][$<b>][$<c>][$<>][$<a]"));

  // Narrowing after replacing the only wide char away!
  const wasWide = "a\u20acb".replace("\u20ac", "X");
  out.push("REPL_NARROW:" + (wasWide === "aXb") + ":" + wasWide);
  const wasWideAll = "a\u20acb\u20acc".replaceAll("\u20ac", "X");
  out.push("REPLALL_NARROW:" + (wasWideAll === "aXbXc") + ":" + wasWideAll);
  const wasWideTpl = "a\u20acb".replace("\u20ac", "$$");
  out.push("REPLTPL_NARROW:" + (wasWideTpl === "a$b") + ":" + wasWideTpl);

  // Additional symbol dispatch, split, concat, repeat, pad, localeCompare, iterator, boxed String tests
  out.push("SYM_NULL:" + JSON.stringify([
    "abc".match({ [Symbol.match]: null, toString() { return "b"; } })[0],
    "abc".search({ [Symbol.search]: null, toString() { return "b"; } }),
    "abc".split({ [Symbol.split]: null, toString() { return "b"; } }),
    "abc".replace({ [Symbol.replace]: null, toString() { return "b"; } }, "X"),
  ]));
  out.push("SYM_BAD:" + check(() => "abc".match({ [Symbol.match]: 123 })));
  out.push("SPLIT_WIDE_EMPTY:" + JSON.stringify("\ud83d\ude00a".split("")));
  out.push("SPLIT_UNDEF:" + JSON.stringify(["abc".split(undefined, 0), "abc".split(undefined, 1), "abc".split(undefined)]));
  out.push("CONCAT_MIX:" + JSON.stringify([
    "".concat(), "a".concat(), "a".concat("b", "c"),
    "a".concat("b", "c", "d", "e", "f", "g", "h", "i", "j", "k"),
    "a".concat("Ω", "b") === "aΩb",
    "".concat("", "", "") === "",
  ]));
  out.push("REP_WIDE:" + JSON.stringify(["Ω".repeat(10).length, "aΩ".repeat(10).length, "Ω".repeat(1) === "Ω"]));
  out.push("PAD_MIX:" + JSON.stringify([
    "Ω".padStart(10, "ab"), "Ω".padEnd(10, "ab"),
    "ab".padStart(10, "Ω"), "ab".padEnd(10, "Ω"),
    "a".padStart(5, "xΩ"), "a".padStart(2, "xΩ") === "xa",
  ]));
  out.push("LC_EQ:" + [
    "abc".localeCompare("abc"),
    "abc".localeCompare(("_" + "abc" + "_").slice(1, -1)),
    "αβγ".localeCompare(("_" + "αβγ" + "_").slice(1, -1)),
    "".localeCompare(""),
    Math.sign("a".localeCompare("b")),
    Math.sign("b".localeCompare("a")),
  ].join(","));
  out.push("ITER:" + JSON.stringify([
    [...""], [..."abc"], [..."a\u00e9\u20ac\ud83d\ude00\ud800b\udc00"],
  ]));
  const bs = new String("hello");
  out.push("BOXED:" + JSON.stringify([bs.length, bs[0], bs.toUpperCase(), bs.slice(1, 4), bs.trim(), bs.replace("l", "L")]));
}

// 10. isWellFormed / toWellFormed
{
  const seqs = ["", "abc", "a\u00e9", "\ud800", "\udbff", "\udc00", "\udfff", "\ud800\udc00", "\udbff\udfff",
    "\udc00\ud800", "\ud800\ud800\udc00", "\ud800\udc00\udc00", "a\ud800b", "a\udc00b",
    "x".repeat(20) + "\ud800" + "y".repeat(20), "x".repeat(20) + "\ud800\udc00" + "y".repeat(20)];
  for (const q of seqs) {
    out.push("WF:" + q.isWellFormed() + ":" + [...q.toWellFormed()].map(c => c.codePointAt(0).toString(16)).join(","));
  }
}

// 11. normalize edge cases
{
  out.push("NORM0:" + check(() => "a".normalize("BAD")));
  out.push("NORM1:" + check(() => "a".normalize(null)));
  out.push("NORM2:" + check(() => "a".normalize("NFC\0")));
  out.push("NORM3:" + check(() => "a".normalize("nfc")));
  out.push("NORM4:" + ("é".normalize("NFC") === "é") + ":" + ("é".normalize("NFD").length) + ":" + ("e\u0301".normalize() === "é"));
  out.push("NORM5:" + ("\ufdfa".normalize("NFKD").length)); // 18-char max expansion!
  out.push("NORM6:" + ("\ufdfa".repeat(10).normalize("NFKD").length)); // triggers ICU buffer overflow retry!
}

// 12. Full Unicode sweep for toUpperCase, toLowerCase, and normalize:
// Every Latin-1 char (0..255, handled by our SIMD path) + established BMP/astral blocks (ICU path).
// Note: we test BMP/astral ranges where Unicode 15.1..17.0 agree (so Node and system ICU match across macOS versions),
// plus all 256 Latin-1 characters, Greek final sigma, Turkish dotted I, eszett, 18-char NFKD expansion, etc.
{
  let hUp = 0, hLo = 0, hNfc = 0, hNfd = 0, hNfkc = 0, hNfkd = 0;
  const hashStr = (h, s) => {
    h = (Math.imul(h, 31) + s.length) | 0;
    for (let i = 0; i < s.length; i++) h = (Math.imul(h, 31) + s.charCodeAt(i)) | 0;
    return h;
  };
  for (let c = 0; c < 256; c++) {
    const s = String.fromCharCode(c);
    hUp = hashStr(hUp, s.toUpperCase());
    hLo = hashStr(hLo, s.toLowerCase());
    hNfc = hashStr(hNfc, s.normalize("NFC"));
    hNfd = hashStr(hNfd, s.normalize("NFD"));
    hNfkc = hashStr(hNfkc, s.normalize("NFKC"));
    hNfkd = hashStr(hNfkd, s.normalize("NFKD"));
  }
  // Latin Extended, Greek, Cyrillic, General Punctuation, CJK Compatibility, Half/Fullwidth, Emoji/Deseret astral
  const ranges = [[0x0100, 0x024f], [0x0370, 0x04ff], [0x1e00, 0x1fff], [0x2100, 0x214f], [0xfb00, 0xfb06], [0xff00, 0xffef], [0x10400, 0x1044f]];
  for (const [lo, hi] of ranges) {
    for (let cp = lo; cp <= hi; cp++) {
      const s = String.fromCodePoint(cp);
      hUp = hashStr(hUp, s.toUpperCase());
      hLo = hashStr(hLo, s.toLowerCase());
      hNfc = hashStr(hNfc, s.normalize("NFC"));
      hNfd = hashStr(hNfd, s.normalize("NFD"));
      hNfkc = hashStr(hNfkc, s.normalize("NFKC"));
      hNfkd = hashStr(hNfkd, s.normalize("NFKD"));
    }
  }
  // Context-sensitive & multi-char cases (Greek final sigma, eszett, dotted I, Latin-1 length 1..32)
  for (const s of ["ß", "aß", "ßa", "a".repeat(20) + "ß", "µ", "ÿ", "aµÿßb", "À×ØÞßà÷øþÿ", "ΑΣ", "ΣΑ", "Σ", "İ", "ﬃ".repeat(25)]) {
    hUp = hashStr(hUp, s.toUpperCase());
    hLo = hashStr(hLo, s.toLowerCase());
  }
  out.push("UNI_SWEEP:" + [hUp, hLo, hNfc, hNfd, hNfkc, hNfkd].join(","));
}

console.log(out.join("\n"));
