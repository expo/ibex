//! Copies that move whole blocks must give what one element at a time gives.
use super::{compile_js, run_vm, run_vm_stepped};

// The answers are Node's.
// @ref LLP 0024.001#21-full-chain-validated-epoch-guard-in-vmstate-iter_proto_clean_epoch
#[test]
fn copies_of_arrays_entries_and_indented_text() {
    let ibc = compile_js(
        r##"
        const text = v => JSON.stringify(v, (k, x) => x === undefined ? "undef" : Object.is(x, -0) ? "-0" : x !== x ? "nan" : x);
        const nums = [1.5, 2, -0, NaN], mixed = ["a", {b: 1}, null], big = Array.from({length: 1030}, (_, i) => i + 0.5);
        print(text(nums.concat(nums)), text(nums.concat(mixed, nums)), text([].concat([], nums, mixed)));
        const joined = [].concat(nums);
        joined[0] = 9; joined.push("s", 1.5); joined.length = 5;
        print(text(joined), text(nums), Object.keys(nums.concat([1, , 3], nums)).join(), nums.concat(1, [undefined]).length);
        print(big.concat(big.map(String), big).filter((x, i) => String(x) !== String(big[i % 1030])).length);
        print(text([1, [2, [3]], [], [[]], [4, , 5]].flat()), [big, mixed, [big]].flat().length, [[big], big].flat(2)[2059]);
        const cut = [1, 2, 3], grown = [1, 2, 3];
        print(text(nums.flatMap((x, i, all) => [x, [i, all.length]])), text(cut.flatMap(x => { cut.length = 1; return x; })),
              text(grown.flatMap(x => { Object.defineProperty(grown, 2, {get() { return "got"; }}); grown.push(0); return [x]; })));
        const entry = ["k", 1];
        Object.defineProperty(entry, 1, {get() { return "read"; }});
        print(text(Object.fromEntries([["a", 1], [2, nums], ["a", 3], ["q"], entry])), text(Object.fromEntries(new Map([["x", 1.5]]))));
        let closes = 0;
        const bad = {[Symbol.iterator]() { return this; }, next() { return {value: 5, done: false}; }, return() { ++closes; return {}; }};
        try { Object.fromEntries(bad); } catch (e) { print(e.name, closes); }
        Array.prototype[1] = "proto";
        print(text([1, , 3].flat()), text([1.5].concat([2, , 3])), text(Object.fromEntries([["h"]])));
        delete Array.prototype[1];
        const tree = {a: [], b: {}, c: [1, [2, {}], {d: "q\"\\,:{}[]\n"}], "k\"{": "", "é": [null, -1.5e30], u: undefined, e: [undefined, [[]]]};
        for (const gap of [2, "\t", "é,", 99]) print(JSON.stringify(tree, null, gap) === JSON.stringify(tree, (k, v) => v, gap), JSON.stringify(tree, null, gap).length);
        print(JSON.stringify([1, {a: "x"}], null, 1).split("\n").join("|"), JSON.stringify("a,b", null, 2), JSON.stringify({}, null, 2));
        "##,
    );
    let expected = r##"[1.5,2,"-0","nan",1.5,2,"-0","nan"] [1.5,2,"-0","nan","a",{"b":1},null,1.5,2,"-0","nan"] [1.5,2,"-0","nan","a",{"b":1},null]
[9,2,"-0","nan","s"] [1.5,2,"-0","nan"] 0,1,2,3,4,6,7,8,9,10 6
0
[1,2,[3],[],4,5] 1034 1029.5
[1.5,[0,4],2,[1,4],"-0",[2,4],"nan",[3,4]] [1] [1,2,"got"]
{"2":[1.5,2,"-0","nan"],"a":3,"q":"undef","k":"read"} {"x":1.5}
TypeError 1
[1,"proto",3] [1.5,2,"proto",3] {"h":"proto"}
true 211
true 170
true 211
true 539
[| 1,| {|  "a": "x"| }|] "a,b" {}"##;
    let normal = run_vm(&ibc, false, false);
    assert_eq!(normal.0, expected);
    assert_eq!(run_vm(&ibc, true, false), normal);
    // A copy that a grant cannot pay for starts again, so use grants that can.
    for grant in [2048, 8192] {
        assert_eq!(run_vm_stepped(&ibc, grant, false).0, expected, "{grant}");
    }
}
