// Fuzz the compact reviver source tree (nodes + branches + match_source + key_matches + build_sources):
// narrow & wide inputs, escaped & unescaped keys/values, numeric/index keys, duplicate keys,
// reordered/deleted/replaced keys, -0 vs +0, Infinity, long midpoint decimals, and nested containers.
let h = 0, calls = 0;
function mix(s) {
  for (let i = 0; i < s.length; i++) h = (Math.imul(h, 16777619) ^ s.charCodeAt(i)) >>> 0;
}

// 1. Escaped keys & values in both narrow and wide JSON texts
for (const tag of ["a", "é", "語", "😀"]) {
  const raw = '{"\\u0061":"\\u0061","\\"":"\\\\\\"","\\n\\t":"\\r\\b\\f\\/","0":-0,"7":1.0,"2":2e1,"7":23e-1,"w":"' + tag + '","z":true,"n":null,"f":false,"inf":1e400,"empty":{},"earr":[],"sub":{"k":"v","k":"v2"}}';
  const log = [];
  const res = JSON.parse(raw, function (k, v, c) {
    calls++;
    log.push(k + ":" + (Object.is(v, -0) ? "-0" : typeof v === "object" ? "obj" : String(v)) + ":" + ("source" in c ? c.source : "-"));
    return v;
  });
  mix(JSON.stringify(res));
  mix(log.join("|"));
}

// 2. Mutations: replace with SameValue (keeps source), replace -0 with +0 (drops source),
//    replace container with equal container (drops children sources), replace scalar with container,
//    replace container with scalar, reorder keys, delete keys, add keys.
{
  const text = '{"m0":0,"neg":-0,"str":"\\u0068i","wide":"語","obj":{"a":1,"b":2},"arr":[10,20],"empty":{},"tail":9.50}';
  const log = [];
  const out = JSON.parse(text, function (k, v, c) {
    calls++;
    if (k === "m0") {
      this.neg = 0;                                // -0 -> +0: drops source
      this.str = "h" + "i";                        // fresh equal string: keeps source
      this.wide = String.fromCharCode(0x8a9e);     // fresh equal wide string: keeps source
      this.obj = { a: 1, b: 2 };                   // new object: children drop source
      this.arr[0] = 10;                            // SameValue number: keeps source
      this.empty = 42;                             // container -> scalar: no source
      delete this.tail;
      this.added = 123;
      this.tail = 9.5;                             // re-added at end with SameValue: keeps source!
    }
    log.push(k + "=" + ("source" in c ? c.source : "-"));
    return v;
  });
  mix(JSON.stringify(out));
  mix(log.join("|"));
}

// 3. Reordered & duplicate objects with wide keys, index keys, escaped keys, and heap-allocated keys
{
  const ks = ["0", "4294967294", "4294967295", "a\"b", "x\\y", "語key", "heap_k_" + 1, "heap_k_" + 2, ""];
  const entries = ks.map((k, i) => JSON.stringify(k) + ":" + (i + 0.25));
  entries.push(JSON.stringify("a\"b") + ":99.50");
  entries.push(JSON.stringify("語key") + ":\"\\u8a9e\"");
  const json = "{" + entries.join(",") + "}";
  const log = [];
  const out = JSON.parse(json, function (k, v, c) {
    calls++;
    if (k === "0") {
      // Force reordering on non-duplicate too by testing a second parse below
      this.extra = 7;
    }
    log.push(k + "=" + ("source" in c ? c.source : "-"));
    return v;
  });
  mix(JSON.stringify(out));
  mix(log.join("|"));
}

// 4. Deterministic random JSON trees parsed with reviver checking context.source
let seed = 0x9e3779b9;
const rnd = (n) => ((seed = (Math.imul(seed, 1664525) + 1013904223) >>> 0) >>> 4) % n;
const atoms = ["0", "1", "10", "a", "b", "c", "a\"b", "語", "k_long_name", ""];
const vals = ["0", "-0", "1.00", "23e-1", "1e400", "true", "false", "null", '"abc"', '"\\u0061\\n\\""', '"語😀"', "{}", "[]"];
function makeJson(d) {
  if (d <= 0 || rnd(3) === 0) return vals[rnd(vals.length)];
  if (rnd(2) === 0) {
    const n = rnd(5);
    const a = [];
    for (let i = 0; i < n; i++) a.push(makeJson(d - 1));
    return "[" + a.join(",") + "]";
  }
  const n = rnd(5);
  const a = [];
  for (let i = 0; i < n; i++) a.push(JSON.stringify(atoms[rnd(atoms.length)]) + ":" + makeJson(d - 1));
  return "{" + a.join(",") + "}";
}
for (let i = 0; i < 600; i++) {
  const s = makeJson(4);
  const srcs = [];
  const v = JSON.parse(s, function (k, val, c) {
    calls++;
    if (c && "source" in c) srcs.push(k + ":" + c.source);
    return val;
  });
  mix(JSON.stringify(v));
  mix(srcs.join(","));
}

// 5. Midpoint decimals through reviver (verifying read_number in match_source)
const midNums = [
  "2.4703282292062327208828439643411e-324",
  "2.4703282292062327208828439643412e-324",
  "1.797693134862315807937289714053e308",
  "1.7976931348623158079372897140531e308",
  "9007199254740992.5",
  "9007199254740993.5",
  "-0.0000000000000000000000000000000000"
];
const midOut = JSON.parse("[" + midNums.join(",") + "]", (k, v, c) => (c && "source" in c) ? c.source + "=" + (Object.is(v, -0) ? "-0" : v) : v);
mix(JSON.stringify(midOut));

console.log(calls, h);
