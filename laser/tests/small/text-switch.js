// Long chains of comparisons with texts: those that are in the program, made while it runs, wide, and not texts at all.
function kind(t) { switch (t) { case "File": return 1; case "Program": return 2; case "EmptyStatement": return 3; case "ExpressionStatement": return 4; case "a": return 5; case "": return 6; case "ä": return 7; case "日本": return 8; case "\u{1F600}": return 9; case "\uD83D\uDE00": return 10; case "undefined": return 11; case "1": return 12; case "toString": return 13; case "\uD83D": return 14; default: return 0 } }
const l = ["File", "Program", "EmptyStatement", "ExpressionStatement", "a", "", "ä", "日本", "\u{1F600}", "\uD83D\uDE00", "undefined", "1", "toString", "\uD83D", "nothing", undefined, null, 1, NaN, true, {}, ["File"], Symbol.iterator];
const made = l.map(x => typeof x === "string" ? [...x].reverse().reverse().join("") : x), cut = l.map(x => typeof x === "string" ? ("xx" + x + "yy").slice(2, -2) : x);
let n = 0; for (let i = 0; i < 300; i++) for (const m of [l, made, cut]) for (const x of m) n = (n * 31 + kind(x)) % 1000003;
console.log(l.map(kind).join(), made.map(kind).join(), cut.map(kind).join(), n);
function only(t) { if (t === "one") return 1; if (t !== "two") { if (t == "three") return 3; if ("four" === t) return 4; return 0 } return 2 }
console.log(["one", "two", "three", "four", "fi" + "ve", "t" + "wo", "THREE".toLowerCase(), String.fromCharCode(102, 111, 117, 114)].map(only).join());
const o = { type: "x" }; let hits = 0; for (let i = 0; i < 2000; i++) { o.type = i % 3 ? "Ident" + (i % 2 ? "ifier" : "") : i % 5 ? "Identifier" : undefined; if (o.type === "Identifier") hits++; else if (o.type === "Ident") hits += 100; else if (o.type === undefined) hits += 10000 } console.log(hits);
const e = "\uD83D" + "\uDE00"; console.log(e === "\u{1F600}", e === "\uD83D\uDE00", "\uD83D\uDE00" === "\u{1F600}", kind(e), e.length, JSON.stringify("\uD83D"));
console.log(({ "\u{1F600}": 1 })["\uD83D\uDE00"], new Map([["\uD83D\uDE00", 2]]).get("\u{1F600}"), "\ud83d\ude00\ud83d" === "\u{1f600}" + "\ud83d");
