// Control flow, closures, strings, and values that can be of several types.
const log = (...a) => { let s = ""; for (const x of a) s += String(x) + " "; console.log(s); };
outer: for (let i = 0; i < 5; i++) { for (let k = 0; k < 5; k++) { if (k === 3) continue outer; if (i === 3) break outer; log(i, k); } }
function sw(x) { let r = ""; switch (x) { case 1: r += "one"; case 2: r += "two"; break; case "s": r += "str"; break; default: r += "def"; case 9: r += "nine"; } return r; } log(sw(1), sw(2), sw("s"), sw(7), sw(9), sw("1"), sw(null));
let n = 0; do { n++; if (n === 2) continue; if (n > 4) break; } while (n < 10); log(n); while (true) { if (n-- < 0) break; } log(n);
function counter() { let c = 0; return { inc: () => ++c, get: () => c }; } const c1 = counter(), c2 = counter(); c1.inc(); c1.inc(); c2.inc(); log(c1.get(), c2.get());
const fs = []; for (let i = 0; i < 3; i++) { let k = i * 10; fs.push(() => { k += i; return k; }); } log(fs[0](), fs[1](), fs[2](), fs[1](), fs[2]());
function compose(f, g) { return (x) => f(g(x)); } log(compose((x) => x + 1, (x) => x * 2)(5), compose((x) => x + "!", (x) => x * 2)(5));
const fib = (k) => (k < 2 ? k : fib(k - 1) + fib(k - 2)); log(fib(20)); function even(k) { return k === 0 ? true : odd(k - 1); } function odd(k) { return k === 0 ? false : even(k - 1); } log(even(100), odd(7), even(7));
function kind(x) { return typeof x + ":" + (x ? "T" : "F") + ":" + (x == null) + ":" + (x === null) + ":" + (x ?? "dflt"); }
log(kind(0), kind(1.5), kind(""), kind("a"), kind(null), kind(undefined), kind(true), kind(false), kind(NaN), kind(-0)); log(typeof kind, typeof {}, typeof [], typeof Math, typeof undefined, typeof fs[0]);
function add(a, b) { return a + b; } log(add(1, 2), add("1", 2), add(1, "2"), add(1.5, 2), add("a", null), add(undefined, 1), add(true, 1), add(null, 1), add("x", 1.5), add("", -0), add("", 1e21));
const s = "Hello, World"; log(s.length, s[0], s[20] === undefined, s.charAt(1), s.charCodeAt(4), s.charCodeAt(99), s.slice(1, 4), s.slice(-5), s.slice(3, -3), s.substring(4, 1), s.substring(7), s.indexOf("o"), s.indexOf("o", 5), s.indexOf("zz"), s.startsWith("Hell"), s.endsWith("ld"), s.includes("lo, W"), s.toUpperCase(), s.toLowerCase());
log("  pad ".trim() + "|", "ab".repeat(3), "7".padStart(3, "0"), "7".padEnd(3) + "|", "a,b,,c".split(",").length, "a,b,,c".split(",").join("|"), "abc".split("").join("-"), "é€😀".length, "é€😀", `t${1 + 1}m${"p"}`);
log("a" < "b", "a" < "B", "abc" < "abd", "ab" < "abc", "10" < "9", "10" < 9, "b" > "a", "x" === "x", "x" + "y" === "xy", "" == 0, "5" == 5, null == undefined, null == 0, "a" !== "b", String.fromCharCode(72));
function either(k) { if (k % 3 === 0) return k; if (k % 3 === 1) return "s" + k; return null; } let e = ""; for (let i = 0; i < 7; i++) { const x = either(i); if (x === null) e += "-"; else if (typeof x === "string") e += x.length; else e += x * 2; } log(e);
function change() { let v = 1; v = "now a string"; log(v); v = [1]; log(v.length); v = null; log(v); } change(); let un; log(un); un = un || 5; log(un); un &&= 6; un ??= 7; log(un); let z = 0; z ||= 3; log(z);
const [p, q] = [1, 2]; let [m1, m2] = [p + q, p - q]; [m1, m2] = [m2, m1]; log(m1, m2); log(((a, b = a * 2, c = a + b) => a + b + c)(1), ((a, b = 5) => a + b)(1, undefined), ((a, b) => b)(1)); log((1, 2, 3), !0, !"", !!"0", void 0, 1 ? 2 : 3);
var hoisted = typeof later; var later = 3; log(hoisted, later); { function inner() { return "in"; } log(inner()); } log((function named(k) { return k ? k + named(k - 1) : 0; })(4)); const r = (() => { for (const x of [1, 2, 3]) if (x > 1) return x; })(); log(r);
