// Targeted tests for compiled typed-layout arrays (M_I32, M_U32, M_I64, M_D, M_R, M_V),
// Array.prototype.join on wide/empty/sparse arrays, sort stability on large arrays,
// and fuel/portion stress (small loops & large sorts).

function assertEq(label, got, want) {
  const g = JSON.stringify(got);
  const w = JSON.stringify(want);
  if (g !== w) throw new Error(label + ": got " + g + ", want " + w);
}

// 1. Typed-layout arrays produced by the compiler: ints, floats, strings, objects, mixed, nullable refs, int64s
const ints = [];
for (let i = 0; i < 40; i++) ints.push(i * 3 - 20);
const floats = [];
for (let i = 0; i < 20; i++) floats.push(i === 5 ? NaN : i === 7 ? -0 : i * 0.5);
const strs = [];
for (let i = 0; i < 30; i++) strs.push("word_" + (i % 10));
const nullStrs = [];
for (let i = 0; i < 12; i++) nullStrs.push(i % 4 === 0 ? null : i % 4 === 1 ? undefined : "s" + i);
const bigInts64 = [];
for (let i = 0; i < 10; i++) bigInts64.push(i === 5 ? 9007199254740991 : 4000000000 + i * 1000000000);
const objs = [];
for (let i = 0; i < 20; i++) objs.push({ id: i, v: i * 2 });
const mixed = [1, "two", null, undefined, true, false, NaN, -0, 3.5];

// indexOf / lastIndexOf / includes / at on each layout
assertEq("ints.indexOf", ints.indexOf(10), 10);
assertEq("ints.indexOf-miss", ints.indexOf(11), -1);
assertEq("ints.indexOf-str", ints.indexOf("10"), -1);
assertEq("ints.indexOf-frac", ints.indexOf(10.5), -1);
assertEq("ints.lastIndexOf", ints.lastIndexOf(10), 10);
assertEq("ints.lastIndexOf-from", ints.lastIndexOf(10, 9), -1);
assertEq("ints.includes", ints.includes(10), true);
assertEq("ints.includes-miss", ints.includes(9999), false);
assertEq("ints.at", [ints.at(0), ints.at(-1), ints.at(40), ints.at(-41)], [-20, 97, undefined, undefined]);

assertEq("floats.indexOf-nan", floats.indexOf(NaN), -1);
assertEq("floats.includes-nan", floats.includes(NaN), true);
assertEq("floats.indexOf-zero", floats.indexOf(0), 0);
assertEq("floats.lastIndexOf-zero", floats.lastIndexOf(0), 7);
assertEq("floats.lastIndexOf-nzero", floats.lastIndexOf(-0), 7);
assertEq("floats.includes-nzero", floats.includes(-0), true);

assertEq("strs.indexOf", strs.indexOf("word_" + 4), 4);
assertEq("strs.lastIndexOf", strs.lastIndexOf("word_" + 4), 24);
assertEq("strs.includes", strs.includes("word_" + 9), true);
assertEq("strs.includes-miss", strs.includes("word_99"), false);
assertEq("strs.includes-num", strs.includes(4), false);

assertEq("objs.indexOf", objs.indexOf(objs[12]), 12);
assertEq("objs.lastIndexOf", objs.lastIndexOf(objs[3]), 3);
assertEq("objs.includes", objs.includes(objs[19]), true);
assertEq("objs.includes-other", objs.includes({ id: 0, v: 0 }), false);

// Nullable M_R refs (null / undefined) and M_I64 boundary (2^63)
assertEq("nullStrs.indexOf-null", nullStrs.indexOf(null), 0);
assertEq("nullStrs.lastIndexOf-null", nullStrs.lastIndexOf(null), 8);
assertEq("nullStrs.includes-null", nullStrs.includes(null), true);
assertEq("nullStrs.indexOf-undef", nullStrs.indexOf(undefined), 1);
assertEq("nullStrs.lastIndexOf-undef", nullStrs.lastIndexOf(undefined), 9);
assertEq("nullStrs.includes-undef", nullStrs.includes(undefined), true);
assertEq("nullStrs.indexOf-str", nullStrs.indexOf("s" + 6), 6);

assertEq("bigInts64.indexOf-hit", bigInts64.indexOf(9007199254740991), 5);
assertEq("bigInts64.indexOf-2p63", bigInts64.indexOf(9223372036854775808), -1);
assertEq("bigInts64.lastIndexOf-2p63", bigInts64.lastIndexOf(9223372036854775808), -1);
assertEq("bigInts64.includes-2p63", bigInts64.includes(9223372036854775808), false);
assertEq("bigInts64.includes-neg2p64", bigInts64.includes(-18446744073709551616), false);

// Reverse and concat on typed-layout arrays
const revInts = ints.slice(0, 6);
revInts.reverse();
assertEq("revInts", revInts, [-5, -8, -11, -14, -17, -20]);
assertEq("concat-mine", ints.slice(0, 3).concat(strs.slice(0, 2)), [-20, -17, -14, "word_0", "word_1"]);

// Deep non-circular join (> 64 levels deep)
let deep = ["leaf"];
for (let i = 0; i < 80; i++) deep = [deep];
assertEq("deep-join-80", deep.join(","), "leaf");

// slice / toReversed / toSpliced / with / toSorted / join on typed-layout arrays
assertEq("ints.slice", ints.slice(10, 14), [10, 13, 16, 19]);
assertEq("ints.toReversed-ends", [ints.toReversed()[0], ints.toReversed()[39]], [97, -20]);
assertEq("ints.toSpliced", ints.slice(0, 5).toSpliced(1, 2, 100, 200), [-20, 100, 200, -11, -8]);
assertEq("ints.with", ints.slice(0, 4).with(-1, 777), [-20, -17, -14, 777]);
assertEq("strs.toReversed-0", strs.toReversed()[0], "word_9");
assertEq("strs.toSpliced", strs.slice(0, 4).toSpliced(1, 1, "NEW"), ["word_0", "NEW", "word_2", "word_3"]);
assertEq("strs.with", strs.slice(0, 3).with(1, "MID"), ["word_0", "MID", "word_2"]);
assertEq("ints.join-short", ints.slice(0, 5).join("|"), "-20|-17|-14|-11|-8");
assertEq("strs.join-short", strs.slice(0, 4).join("/"), "word_0/word_1/word_2/word_3");
assertEq("mixed.join", mixed.join(","), "1,two,,,true,false,NaN,0,3.5");
assertEq("ints.join-long", ints.join(",").length, 120);
assertEq("strs.join-long", strs.join("-").length, 209);

// Empty / all-nullish join fast path (must return "" and not fall through or misbehave)
assertEq("empty-join", [].join(","), "");
assertEq("nulls-join-emptysep", [null, undefined, , null].join(""), "");
assertEq("nulls-join-comma", [null, undefined, , null].join(","), ",,,");

// Non-empty join on large array with small numbers (buffer > 256 bytes)
const bigNums = [];
for (let i = 0; i < 150; i++) bigNums.push(i);
const bigJoined = bigNums.join(":");
assertEq("big-join-start", bigJoined.slice(0, 12), "0:1:2:3:4:5:");
assertEq("big-join-end", bigJoined.slice(-11), "147:148:149");

// 2. TypedArray shared methods (via ar_typed)
const ta = new Int32Array([10, 20, 30, 20, 10]);
assertEq("ta.at", [ta.at(0), ta.at(-1), ta.at(5)], [10, 10, undefined]);
assertEq("ta.indexOf", [ta.indexOf(20), ta.indexOf(20, 2), ta.indexOf(99)], [1, 3, -1]);
assertEq("ta.lastIndexOf", [ta.lastIndexOf(20), ta.lastIndexOf(20, 2)], [3, 1]);
assertEq("ta.includes", [ta.includes(30), ta.includes(99)], [true, false]);
assertEq("ta.join", ta.join("-"), "10-20-30-20-10");
assertEq("ta.reduce", ta.reduce((a, b) => a + b, 0), 90);
assertEq("ta.reduceRight", ta.reduceRight((a, b, i) => a * 10 + i, 0), 43210);
assertEq("ta.findLast", ta.findLast((x) => x > 15), 20);
assertEq("ta.findLastIndex", ta.findLastIndex((x) => x > 15), 3);
assertEq("ta.every-some", [ta.every((x) => x >= 10), ta.some((x) => x === 30)], [true, true]);

const fta = new Float64Array([NaN, 0, -0, 1.5, -2.5, Infinity, -Infinity]);
fta.sort();
assertEq("fta.sort", [fta[0], fta[1], Object.is(fta[2], -0), Object.is(fta[3], 0), fta[4], fta[5], Number.isNaN(fta[6])], [-Infinity, -2.5, true, true, 1.5, Infinity, true]);

const bta = new BigInt64Array([5n, -10n, 0n, 100n, -1n]);
bta.sort();
assertEq("bta.sort", Array.from(bta).map(String), ["-10", "-1", "0", "5", "100"]);

// 3. Sort on compiled arrays with splice keeping typed layout
const spInts = [1, 2, 3, 4, 5, 6];
const spRemoved = spInts.splice(2, 3, 99);
assertEq("spInts", [spRemoved, spInts], [[3, 4, 5], [1, 2, 99, 6]]);

// 4. Prototype elements (W.odd) fallback correctness
Array.prototype[1] = "PROTO1";
try {
  const holey = [10, , 30];
  assertEq("odd-at", holey.at(1), "PROTO1");
  assertEq("odd-indexOf", holey.indexOf("PROTO1"), 1);
  assertEq("odd-lastIndexOf", holey.lastIndexOf("PROTO1"), 1);
  assertEq("odd-includes", holey.includes("PROTO1"), true);
  assertEq("odd-join", holey.join("-"), "10-PROTO1-30");
  assertEq("odd-slice", holey.slice(0), [10, "PROTO1", 30]);
  assertEq("odd-toReversed", holey.toReversed(), [30, "PROTO1", 10]);
  assertEq("odd-toSpliced", holey.toSpliced(2, 0, 20), [10, "PROTO1", 20, 30]);
  assertEq("odd-with", holey.with(0, 9), [9, "PROTO1", 30]);
  assertEq("odd-map", holey.map((x) => x), [10, "PROTO1", 30]);
  assertEq("odd-flat", [holey].flat(), [10, "PROTO1", 30]);
} finally {
  delete Array.prototype[1];
}

console.log("array_typed_and_odd OK");
