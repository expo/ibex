// Text and regular expressions, with everything that JavaScript has for them.
console.log("a-b_c".replace(/[-_](\w)/g, (m, c, i) => c.toUpperCase() + i), "aaa".replace("a", "$&$&"), "x".replaceAll("x", "$$"), "2020-01-02".replace(/(?<y>\d+)-(?<m>\d+)-(?<d>\d+)/, "$<d>/$<m>/$1"));
const m = /(?<year>\d{4})-(\d\d)?/.exec("on 2024-05 x"); console.log(m, m.groups.year, m.index, m.input);
console.log([..."a1b22c333".matchAll(/[a-z](\d+)/g)].map(m => m[1] + "@" + m.index), "abc".match(/z/), "abcabc".match(/b/g), "a,b;c".split(/[,;]/), "abc".split(""), "a1b2".split(/(\d)/), "x".split("x"), "abc".search(/c/));
const re = /a(b)?/gy; re.lastIndex = 1; console.log(re.test("xab"), re.lastIndex, re.test("xab"), re.lastIndex, re.flags, re.source, String(re), re.sticky, re.global);
console.log(/^\p{Lu}\p{L}+$/u.test("Élan"), /\u{1F600}/u.test("😀"), "😀x".match(/./gu), /^.$/.test("😀"), /[\p{L}--[a-z]]/v.test("a"), /(?<=\$)\d+/.exec("cost $42")[0], /(?<!\$)\b\d+/.exec("cost $42 17")[0], /(a)|(b)/.exec("b"), /\bfoo\b/i.test("a FOO b"), /a.c/s.test("a\nc"), /^b/m.test("a\nb"));
console.log(/(\d+)\s\1/.test("12 12"), /(?:a|ab)(?:c|bcd)(d*)/.exec("abcd"), /(z)((a+)?(b+)?(c))*/.exec("zaacbbbcac"), /a{2,3}?/.exec("aaaa")[0], /[^]/.test("\n"), /\cJ/.test("\n"), /[\b]/.test("\b"), /\x41\u0042/.test("AB"));
console.log("ß".toUpperCase(), "İ".toLowerCase().length, "ΑΣ".toLowerCase(), "é".normalize("NFD").length, "e\u0301".normalize().length, "ab".localeCompare("b"), "a".codePointAt(0), "😀".codePointAt(0), "😀".charCodeAt(1), String.fromCodePoint(128512, 97), String.raw`a\n${1}b`);
console.log("abc".at(-1), "abc".padStart(6, "12"), "abc".padEnd(5) + "|", " \t x \n".trim(), "ab".repeat(3), "abcabc".lastIndexOf("b"), "abcabc".indexOf("c", 3), "abc".includes("bc"), "abc".startsWith("b", 1), "abc".endsWith("b", 2), "abcdef".slice(-3, -1), "abcdef".substring(4, 1), "abcdef".substr(-3, 2));
function tag(s, ...v) { return s.raw.join("|") + v.join() + s.length + (s === tag.last) + ((tag.last = s), "") } const run = () => tag`a${1}\n${2}c`; console.log(run(), run());
console.log("\u{1F600}".length, "a\
b", "\x41", '\0'.length, "abc"[1], "abc"["length"], "abc"[9], [..."h😀i"], "a\u2028b".length, JSON.stringify("tab\t\"q\" \\ \u0001"));
console.log("aXbX".replace(/x/gi, ""), "abc".replace(/(b)/, "[$1$2$`$']"), "aaa".lastIndexOf("a", 1), "a\nb".split("\n"), "%20é ü".length, encodeURIComponent("é &/ü"), encodeURI("é &/ü?x=1"), decodeURIComponent("%C3%A9%20"), escape("é u"), unescape("%E9%u0041"));
try { decodeURIComponent("%zz") } catch (e) { console.log(e.name, e.message) } try { new RegExp("(") } catch (e) { console.log(e.name, e.message) } try { "x".repeat(-1) } catch (e) { console.log(e.name, e.message) }
console.log(new RegExp("a/b", "g"), new RegExp(/x/g, "i").flags, RegExp("\\d+").test("12"), RegExp.prototype.toString.call(/a/g), /[/]\/x/.source, new RegExp("").source, new RegExp("\n").source);
class R extends RegExp { exec(s) { const r = super.exec(s); if (r) r.extra = "e"; return r } } console.log(new R("a", "g").exec("cat").extra, "cat".replace(new R("a"), "u"), new R("t") instanceof RegExp);
console.log("aBc".toUpperCase(), "z".localeCompare("a"), ["b", "a", "C"].sort(), ["b", "a", "C"].sort((x, y) => x.localeCompare(y)), "a-b-c".split("-", 2), "abc".concat(1, null), "\ud83d".isWellFormed(), "\ud83dx".toWellFormed() === "\ufffdx");
let big = ""; for (let i = 0; i < 1000; i++) big += i % 7; console.log(big.length, big.slice(990), big.match(/0123456/g).length);
console.log(/(?<a>x)|(?<b>y)/.exec("y").groups.b, "x1y2".replace(/(?<l>[a-z])(?<n>\d)/g, (...a) => a.at(-1).n + a.at(-1).l), /a/d.exec("cba").indices[0], "aa".replace(/a/g, () => "$1"), "abc".replace("b", (m, i, s) => `[${m}${i}${s}]`));
