// Reading a long text that is a view of another one, unit by unit, in functions that are compiled.
const sum = (s) => { let h = 7; for (let i = 0; i < s.length; i++) h = (h * 31 + s.charCodeAt(i)) >>> 0; return s.length + ":" + h; };
const by = (s) => { let h = 7; for (let i = 0; i < s.length; i++) h = (h * 33 ^ (s[i] === "b" ? 5 : s[i] === "漢" ? 9 : 1)) >>> 0; return h; };
const o = { t: "a".repeat(300) }, w = { t: "é".repeat(300) }, steps = [];
for (let i = 0; i < 20; i++) { steps.push(o.t, w.t); o.t += "b" + i; w.t += i % 5 ? "é" : "漢字"; }
console.log(steps.map(sum).join(" ")); console.log(steps.map(by).join(" "));
// Pieces that are cut off again and again.
let rest = "one, two, three, four and five; ".repeat(60), cuts = 0, all = 0;
while (rest.length > 40) { rest = rest.slice(7); cuts++; for (let i = rest.length - 3; i < rest.length; i++) all = (all * 31 + rest.charCodeAt(i)) >>> 0; all = (all + rest.charCodeAt(cuts % 9)) >>> 0; }
console.log(cuts, all, sum(rest));
// Zero is no more true as a big integer than as a number.
const yes = (x) => x ? "yes" : "no", not = (x) => !x, or = (x, y) => x || y, and = (x, y) => x && y;
const any = [0n, 1n, -0n, 0, 1, "", "0", null, undefined, [], NaN, 2n ** 70n, 5n - 5n];
for (let i = 0; i < 100; i++) any.map(yes);
console.log(any.map(yes).join(), any.map(not).join(), any.map((x) => typeof or(x, "other")).join(), any.map((x) => typeof and(x, "other")).join());
