// Stress test for tiny fuel portions (`FUEL=...`) and GC=2 across array methods and sorting.
// Ensures `turn()` / `spend()` never confuse "fuel portion refilled" with "failed", and that
// large loops and sorts give exact results under tight fuel/GC transitions.

function assertEq(label, got, want) {
  const g = JSON.stringify(got);
  const w = JSON.stringify(want);
  if (g !== w) throw new Error(label + ": got " + g + ", want " + w);
}

// 1. Long loops over plain, sparse, and array-like objects (crosses many fuel portions)
const bigLike = { length: 400 };
for (let i = 0; i < 400; i++) bigLike[i] = (i * 37) % 101;
assertEq("like-indexOf", Array.prototype.indexOf.call(bigLike, 99), 60);
assertEq("like-lastIndexOf", Array.prototype.lastIndexOf.call(bigLike, 99), 363);
assertEq("like-includes", Array.prototype.includes.call(bigLike, 99), true);
assertEq("like-includes-miss", Array.prototype.includes.call(bigLike, 102), false);
assertEq("like-slice", Array.prototype.slice.call(bigLike, 10, 15), [67, 3, 40, 77, 13]);
assertEq("like-reduce", Array.prototype.reduce.call(bigLike, (a, b) => a + b, 0), 19964);
assertEq("like-reduceRight", Array.prototype.reduceRight.call(bigLike, (a, b) => a + b, 0), 19964);
assertEq("like-toReversed-0", Array.prototype.toReversed.call(bigLike)[0], bigLike[399]);
assertEq("like-toSpliced-len", Array.prototype.toSpliced.call(bigLike, 50, 100, 1, 2, 3).length, 303);
assertEq("like-with", Array.prototype.with.call(bigLike, 200, 999)[200], 999);
assertEq("like-join-len", Array.prototype.join.call(bigLike, ",").length, 1163);

// 2. Large sorts (text-only, mixed default, numeric TypedArray, custom comparator)
const strs = [];
for (let i = 0; i < 500; i++) strs.push("k" + ((i * 73 + 19) % 500));
const sortedStrs = strs.toSorted();
assertEq("strs-first-last", [sortedStrs[0], sortedStrs[499], sortedStrs.length], ["k0", "k99", 500]);

const mixed = [];
for (let i = 0; i < 300; i++) mixed.push(i % 2 === 0 ? (i * 17) % 300 : "s" + ((i * 23) % 300));
const sortedMixed = mixed.toSorted();
assertEq("mixed-len", sortedMixed.length, 300);
assertEq("mixed-order", String(sortedMixed[0]) <= String(sortedMixed[150]) && String(sortedMixed[150]) <= String(sortedMixed[299]), true);

const ta = new Float64Array(400);
for (let i = 0; i < 400; i++) ta[i] = i === 10 ? NaN : i === 20 ? -0 : ((i * 97) % 400) - 200;
ta.sort();
assertEq("ta-sort-ends", [ta[0], ta[398], Number.isNaN(ta[399])], [-200, 199, true]);

const nums = [];
for (let i = 0; i < 400; i++) nums.push((i * 131) % 400);
nums.sort((a, b) => a - b);
assertEq("nums-cmp-sort", [nums[0], nums[200], nums[399]], [0, 200, 399]);

// 3. Large fast-path join (hits ask_spend in join_fast)
const joinNums = [];
for (let i = 0; i < 600; i++) joinNums.push(i);
const j = joinNums.join(",");
assertEq("join-fast-len", j.length, 2289);
assertEq("join-fast-ends", [j.slice(0, 9), j.slice(-7)], ["0,1,2,3,4", "598,599"]);

// 4. Slow shift / unshift / splice / reverse / fill / copyWithin on array-like objects
const sh = { length: 120 };
for (let i = 0; i < 120; i++) sh[i] = i;
assertEq("like-shift", Array.prototype.shift.call(sh), 0);
assertEq("like-shift-after", [sh.length, sh[0], sh[118]], [119, 1, 119]);
assertEq("like-unshift", Array.prototype.unshift.call(sh, -2, -1), 121);
assertEq("like-unshift-after", [sh[0], sh[2], sh[120]], [-2, 1, 119]);
Array.prototype.reverse.call(sh);
assertEq("like-reverse", [sh[0], sh[120]], [119, -2]);
Array.prototype.copyWithin.call(sh, 10, 0, 50);
assertEq("like-copyWithin", [sh[10], sh[59]], [119, 70]);
Array.prototype.fill.call(sh, 42, 20, 80);
assertEq("like-fill", [sh[19], sh[20], sh[79], sh[80]], [110, 42, 42, 39]);
const sp = Array.prototype.splice.call(sh, 10, 50, 7, 8, 9);
assertEq("like-splice", [sp.length, sh.length, sh[10], sh[12]], [50, 74, 7, 9]);

console.log("array_fuel OK");
