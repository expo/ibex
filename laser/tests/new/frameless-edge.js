// Edge test for frameless g_get, g_geti, map_find_str, k_push_more, k_at_more, str_cat2, str_cat3
// 1. str_cat2 & str_cat3 across lengths 0..80 (boundary at 8, 16, 32, 64, 65), UTF-16, and string equality (word zero-padding!)
const pieces = ["", "a", "ab", "abc", "abcd", "12345678", "123456789", "0123456789abcdef", "0123456789abcdef0", "x".repeat(32), "y".repeat(33), "z".repeat(63), "w".repeat(64), "q".repeat(65), "héllo", "😀"];
let ok2 = 0, ok3 = 0;
const sSet = new Set();
for (let i = 0; i < pieces.length; i++) {
  for (let j = 0; j < pieces.length; j++) {
    const a = pieces[i], b = pieces[j];
    const c = a + b;
    // Build same string via join to verify zero-padded word equality in Set/Map & ===
    const ref = [a, b].join("");
    if (c === ref && c.length === a.length + b.length) ok2++;
    sSet.add(c);
    if (!sSet.has(ref)) throw new Error("Set miss2: " + i + "," + j);
  }
}
for (let i = 0; i < 8; i++) {
  for (let j = 0; j < 8; j++) {
    for (let k = 0; k < 8; k++) {
      const a = pieces[i], b = pieces[j], d = pieces[k];
      const c = `${a}${b}${d}`;
      const ref = [a, b, d].join("");
      if (c === ref && c.length === a.length + b.length + d.length) ok3++;
      sSet.add(c);
      if (!sSet.has(ref)) throw new Error("Set miss3: " + i + "," + j + "," + k);
    }
  }
}
console.log("cat:", ok2, ok3, sSet.size);

// 2. map_find_str with cap <= 8 and cap > 8, long strings (>8B) that share first 8 bytes (hash/prefix collision!)
const mSmall = new Map([["prefix01_aaa", 1], ["prefix01_bbb", 2], ["short", 3], ["", 4]]);
const kA = "prefix01_" + "aaa", kB = "prefix01_" + "bbb", kC = "prefix01_" + "ccc";
console.log("mSmall:", mSmall.get(kA), mSmall.get(kB), mSmall.get(kC), mSmall.get("sh" + "ort"), mSmall.get(""));
const mBig = new Map();
for (let i = 0; i < 40; i++) mBig.set("prefix01_item_" + i, i * 10);
mBig.set("", 999);
console.log("mBig:", mBig.get("prefix01_" + "item_0"), mBig.get("prefix01_" + "item_39"), mBig.get("prefix01_" + "item_99"), mBig.get(""));

// 3. g_get on Map/Set with own extra property vs bare Map/Set
const mp = new Map([[1, 2]]);
console.log("map_bare:", typeof mp.get, mp.size);
mp.custom = 42;
mp.get = () => "overridden";
console.log("map_extra:", mp.custom, mp.get(1));

// 4. g_geti on K_REC with M_I32 / M_D / M_B / M_V / M_R fields
function makeRec(i) { return { num: i, flt: i + 0.5, flag: i % 2 === 0, str: "s" + i, any: i % 3 === 0 ? i : "x" }; }
const recs = [makeRec(1), makeRec(2), makeRec(3)];
const keys = ["num", "flt", "flag", "str", "any", "missing"];
const vals = [];
for (const r of recs) for (const k of keys) vals.push(r[k]);
console.log("g_geti:", vals.join(","));

// 5. k_push_more & k_at_more on typed arrays (M_R, M_V, M_I32, M_D) & G_ARRX (plain + sealed + non-writable length)
function doPush(a, x) { return a.push(x); }
function doAt(a, i) { return a.at(i); }
const aStr = ["a", "b"];
const aInt = [1, 2];
const aFlt = [1.5, 2.5];
const aMix = [1, "x"];
const aEx = [10, 20]; aEx.extra = 1;
console.log("push:", doPush(aStr, "c"), doPush(aInt, 3), doPush(aFlt, 3.5), doPush(aMix, true), doPush(aEx, 30));
console.log("at:", doAt(aStr, -1), doAt(aInt, -1), doAt(aFlt, -1), doAt(aMix, -1), doAt(aEx, -1), doAt(aStr, -1.9), doAt(aStr, 99));
// Unfit push must loosen cleanly!
console.log("unfit_push:", doPush(aStr, 999), aStr.join(","));
const aSealed = [1, 2]; aSealed.extra = 1; Object.seal(aSealed);
let sealErr = "none";
try { doPush(aSealed, 3); } catch (e) { sealErr = e.name; }
console.log("sealed:", sealErr, aSealed.length);
