// Regular expressions in the notes: with every flag, on texts of both kinds, the same one in two places, and some that can't be noted
const two = (re, ...l) => l.map(s => { re.lastIndex = 0; return s.replace(re, "<$&>"); }).join("|");
console.log(two(/a+/, "caab", "caabя"), two(/A+/gi, "caab aa"), two(/^b/m, "a\nb"), two(/a.b/s, "a\nb"), two(/\u{1F600}/u, "x😀"), two(/[\p{L}--[a-z]]/v, "aB"), two(/b/y, "b", "ab"), two(/(?<n>x)/d, "x"), two(/a/dgimsy, "aA"));
console.log(two(/a+/, "zzaa"), two(new RegExp("a+"), "za"), two(new RegExp("a+", "g"), "a aa"), two(new RegExp("é\n\u2028"), "é\n\u2028"), two(/日/, "日本", "a"));
console.log(new RegExp("a".repeat(4000)).test("a".repeat(4000)), new RegExp("a".repeat(4001)).test("a".repeat(4001)), new RegExp("").test(""), new RegExp("\ud83d").test("\ud83d"));
const never = /never/; console.log(never.source); for (let i = 0; i < 40; i++) /^(?:foo|bar|constructor)$/.test(i % 2 ? "foo" : "fooя");
