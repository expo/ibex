// Targeted tests for RegExp grammar, flags, edge cases, views (slices), and prototype overrides.
const log = (...a) => console.log(...a.map(x => typeof x === "string" ? x : JSON.stringify(x)));

// 1. All flags & flag getters & flags ordering
{
  const r = new RegExp("abc", "yvsmigd".replace("u", ""));
  log("flags-v", r.flags, r.hasIndices, r.global, r.ignoreCase, r.multiline, r.dotAll, r.unicode, r.unicodeSets, r.sticky);
  const r2 = new RegExp("abc", "ysmigd".replace("v", "") + "u");
  log("flags-u", r2.flags, r2.unicode, r2.unicodeSets);
  for (const bad of ["uu", "uv", "vu", "gg", "z", "G", "abc"]) {
    try { new RegExp("a", bad); log("bad-flag-missed", bad); } catch (e) { log("bad-flag", bad, e.name); }
  }
  log("proto-getters", RegExp.prototype.source, RegExp.prototype.global, RegExp.prototype.flags);
}

// 2. Source escaping (slashes, line terminators, char classes, empty)
{
  for (const src of ["", "/", "\\/", "[/]", "a\nb\rc\u2028d\u2029e", "\\\n", "a\\/b/c"]) {
    const r = new RegExp(src);
    log("src", JSON.stringify(r.source), r.toString());
  }
}

// 3. RegExp.escape (ES2025): leading ASCII alnum, syntax chars, control escapes, punct, spaces, lone surrogates, valid surrogate pairs
{
  for (const s of ["", "a", "0", "Z", "foo", "^$\\.*+?()[]{}|/", "\t\n\v\f\r", ",-=<>#&!%:;@~'`\"", " \u00a0\u2028\u2029\u3000", "\uD800", "\uDC00", "\uD83D\uDE00", "a\uD800b\uDC00c"]) {
    log("esc", JSON.stringify(RegExp.escape(s)));
  }
  for (const bad of [123, null, undefined, {}, /a/]) {
    try { RegExp.escape(bad); log("esc-bad-missed"); } catch (e) { log("esc-bad", e.name); }
  }
}

// 4. Modifiers (?ims-ims:...)
{
  log("mod1", /(?i:abc)def/.test("ABCdef"), /(?i:abc)def/.test("ABCDEF"));
  log("mod2", /(?-i:abc)def/i.test("abcDEF"), /(?-i:abc)def/i.test("ABCdef"));
  log("mod3", /(?s:.)./.test("\na"), /(?s:.)./.test("\n\n"));
  log("mod4", /(?m:^b)/.test("a\nb"), /(?-m:^b)/m.test("a\nb"));
  log("mod5", /(?im-s:^a.)/s.test("x\nA\n"), /(?im-s:^a.)/s.test("x\nAb"));
  for (const bad of ["(?-:", "(?:", "(?ii:a)", "(?i-i:a)", "(?x:a)", "(?--i:a)"]) {
    try { new RegExp(bad); log("mod-bad-missed", bad); } catch (e) { log("mod-bad", bad, e.name); }
  }
}

// 5. Duplicate named capturing groups + indices + backreferences + replace $<name>
{
  const r = /(?:(?<x>a)(?<y>1)|(?<x>b)(?<y>2))-\k<x>/dg;
  const m1 = r.exec("a1-a b2-b");
  const m2 = r.exec("a1-a b2-b");
  log("dup1", m1[0], m1.groups, m1.indices, m1.indices.groups);
  log("dup2", m2[0], m2.groups, m2.indices, m2.indices.groups);
  log("dup-rep", "a1-a b2-b".replace(r, "[$<x>:$<y>]"));
  try { new RegExp("(?<a>x)(?<a>y)"); log("dup-err-missed"); } catch (e) { log("dup-err", e.name); }
}

// 6. UnicodeSets (v flag): nested classes, --, &&, \q{a|b}, \P{...} with i
{
  const r1 = new RegExp("[\\p{ASCII_Hex_Digit}--[0-9]]+", "v");
  log("v-sub", r1.exec("09abCF12"));
  const r2 = new RegExp("[\\p{Script=Greek}&&\\p{Letter}]+", "v");
  log("v-and", r2.exec("123αβγ456"));
  const r3 = new RegExp("[\\q{a|b|c}]+", "v");
  log("v-q", r3.exec("zzabcz"));
  const r4 = new RegExp("[^\\P{Lowercase_Letter}]+", "v");
  log("v-neg", r4.exec("ABCdefGHI"));
}

// 7. Surrogate pairs & Unicode lastIndex midpoint handling & zero-width advance
{
  const s = "a😀b😀c";
  const r = /😀|(?<=😀)/gu;
  const out = [];
  let m;
  while ((m = r.exec(s))) {
    out.push([m[0], m.index, r.lastIndex]);
    if (m[0] === "") r.lastIndex += 1; // deliberately put in middle or next
  }
  log("surr-exec", out);
  const r2 = /./gu;
  r2.lastIndex = 2; // middle of 😀 (indices 1,2)
  log("surr-mid", r2.exec(s), r2.lastIndex);
  log("surr-split", s.split(/(?:)/u));
  log("surr-match", s.match(/(?:)/gu).length);
  log("surr-rep", s.replace(/(?:)/gu, "|"));
}

// 8. Lookbehind with backreferences, alternations, nested quantifiers
{
  log("lb1", /(?<=(\w+)-\1)X/.exec("ab-abX"));
  log("lb2", /(?<=a|ab)c/.exec("abc"));
  log("lb3", /(?<!\d{2})x/.exec("1x 12x 3x"));
  log("lb4", /(?<=(a+)(b+))c/.exec("aaabbc"));
  log("lb5", /(?<=(\w)\1)z/i.exec("aAz"));
}

// 9. Empty-match loop prevention (R_SETPOS / R_CHKPOS) & high-count quantifiers (R_LOOPC)
{
  log("emp1", /(a*)*/.exec("aaa"));
  log("emp2", /(a*?)*?/.exec("aaa"));
  log("emp3", /(a*){2,5}/.exec(""));
  log("emp4", /(?:a?){3,6}/.exec("aa"));
  log("emp5", /(a*){10,20}/.exec("aa"));
  log("emp6", /(?:a|b){500}/.exec("ab".repeat(250))[0].length);
  log("emp7", /(?:a|b){500}?/.exec("ab".repeat(300))[0].length);
}

// 10. Views (long slices > 8 chars, tested under GC=2 & SLICES=2)
{
  const big = "0123456789abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ".repeat(4);
  const v8 = big.slice(15, 140);
  log("view8-match", v8.match(/[a-z]{5,}/g).slice(0, 4));
  log("view8-rep", v8.replace(/([a-z]{3})([A-Z]{3})/g, "$2-$1").slice(0, 30));
  log("view8-split", v8.split(/[0-9]+/).length);
  const big16 = "αβγδεζηθικλμνξοπρστυφχψω😀😎🎉🚀".repeat(5);
  const v16 = big16.slice(10, 90);
  log("view16-match", v16.match(/[\p{L}]+|😀/gu).slice(0, 5));
  log("view16-rep", v16.replace(/😀/gu, "★").slice(0, 19));
  log("view16-rep-len", v16.replace(/😀/gu, "★").length, v16.replace(/😀/gu, "★").charCodeAt(19));
}

// 11. RegExp.prototype.compile & frozen lastIndex
{
  const r = /abc/g;
  r.lastIndex = 2;
  r.compile("def", "i");
  log("compile", r.source, r.flags, r.lastIndex, r.exec("DEF"));
  const fr = Object.freeze(/a/g);
  try { fr.compile("b"); log("compile-frozen-missed"); } catch (e) { log("compile-frozen", e.name); }
}

// 12. Custom RegExp subclasses, Symbol.species, custom exec, custom flags, non-usual paths
{
  let trace = [];
  const fake = {
    lastIndex: 0,
    get flags() { return "g"; },
    get global() { return true; },
    get unicode() { return false; },
    exec(s) {
      trace.push("exec:" + this.lastIndex);
      if (this.lastIndex === 0) { this.lastIndex = 2; return Object.assign(["ab", "b"], { index: 0, groups: { g: "G" } }); }
      if (this.lastIndex === 2) { this.lastIndex = 2; return Object.assign([""], { index: 2, groups: undefined }); }
      return null;
    }
  };
  log("fake-match", RegExp.prototype[Symbol.match].call(fake, "abcd"));
  fake.lastIndex = 0;
  log("fake-rep", RegExp.prototype[Symbol.replace].call(fake, "abcd", "<$&$1:$<g>>"));
  fake.lastIndex = 0;
  log("fake-rep-fn", RegExp.prototype[Symbol.replace].call(fake, "abcd", (...a) => a.join("|")));
  log("fake-trace", trace.join(","));

  class SubRe extends RegExp {
    constructor(p, f) { super(p, f); this.tag = "sub"; }
  }
  const sr = new SubRe("(\\d+)", "g");
  log("sub-matchall", [...("a1b22c".matchAll(sr))].map(m => [m[0], m[1], m.index]));
  log("sub-split", "a1b22c".split(sr));
}

// 13. Non-usual search restoring lastIndex (including -0 vs +0 SameValue check)
{
  let sets = [];
  const obj = {
    _li: -0,
    get lastIndex() { return this._li; },
    set lastIndex(v) { sets.push(Object.is(v, -0) ? "-0" : String(v)); this._li = v; },
    exec() { return { index: 7 }; }
  };
  const idx = RegExp.prototype[Symbol.search].call(obj, "hello");
  log("search-neg0", idx, sets);
}

// 14. Dynamic RegExp GC reclamation stress (makes thousands of unique patterns; live one inside replace callback stays valid!)
{
  let keep = new RegExp("([a-z]+)", "g");
  let hits = 0;
  const out = "one two three four five".replace(keep, (m, g) => {
    for (let i = 0; i < 200; i++) {
      const tmp = new RegExp("(?<n" + i + ">x)" + i + "|[a-z]{1,3}", "g");
      if (tmp.test("x" + i)) hits++;
    }
    return g.toUpperCase();
  });
  log("gc-reclaim", out, hits);
}
