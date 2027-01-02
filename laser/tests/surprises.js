// Programs in which something is not what compiled code takes for granted: missing elements, elements taken from empty
// arrays, objects used as numbers or text, writes past the end, and what comes after that.
const log = [];
const say = (...a) => { log.push(a.join(" ")); };

// An element that is not there where the program goes on with it as a number, or as an object.
function sumTo(a, n) { let s = 0; for (let i = 0; i < n; i++) s += a[i]; return s; }
say(sumTo([1, 2, 3], 3), sumTo([1, 2, 3], 5), sumTo([4, 5], 2));
function names(l, n) { const r = []; for (let i = 0; i < n; i++) { const p = l[i]; r.push(p ? p.name : "none"); } return r.join(); }
say(names([{ name: "a" }, { name: "b" }], 2), names([{ name: "c" }], 3));
function last(l) { return l[l.length - 1]; }
say(last([7, 8]), last([]), typeof last([]), last([7, 8]) + 1, last([]) + 1);

// Taking from an empty array.
function drain(a, n) { let t = 0; for (let i = 0; i < n; i++) { const x = a.pop(); t = t * 10 + (x === undefined ? 9 : x); } return t; }
say(drain([1, 2, 3], 3), drain([1, 2, 3], 5), drain([1, 2, 3], 2));
function drainText(a, n) { let t = ""; for (let i = 0; i < n; i++) t += a.shift(); return t; }
say(drainText(["x", "y"], 2), drainText(["x", "y"], 3));

// Objects as numbers and text.
class Money { constructor(n) { this.n = n; } valueOf() { return this.n; } toString() { return "$" + this.n; } }
const m = new Money(5);
say(m + 1, `${m}`, m * 2, m > 4, m < 4, String(m), "" + m, +m, -m, m == 5, m == "5", [m, m].join("-"));
const plain = { a: 1 }, list = [1, [2, 3], "x"];
say(plain + "", `${plain}`, list + "", `<${list}>`, plain + 1, isNaN(plain * 1), [5] * 2, [] + [], [] * 1);

// Writing past the end.
function spread(n, step) { const a = []; for (let i = 0; i < n; i++) a[i * step] = i; return a; }
say(spread(4, 1).length, spread(4, 3).length, spread(4, 3)[3], spread(4, 3)[4], spread(3, 2).join("|"));
const grid = []; grid[2] = [1]; say(grid.length, grid[0], grid[2][0]); grid[0] = [5, 6]; say(grid[0].length, grid[1] === undefined);

// Changes of the length.
const cut = [1, 2, 3, 4]; cut.length = 2; say(cut.join(), cut.length); cut.length = 4; say(cut.length, cut[3], cut.join()); cut.push(9); say(cut.join());

// Going on in callbacks after a callback had to give up.
const counts = [3, 1, 2];
const other = [[1, 2], [3], []];
say(counts.map((n) => other[n - 1][0]).join(), counts.filter((n) => other[n - 1][0]).join(), counts.some((n) => other[n - 1][0] === undefined), counts.every((n) => other[n - 1][0] === undefined));
say(counts.find((n) => other[n - 1][0] === undefined), counts.findIndex((n) => other[n - 1][0] === undefined), counts.reduce((t, n) => t + (other[n - 1][0] || 100), 0));
const seen = []; counts.forEach((n, i, all) => { seen.push(other[n - 1][0], i, all.length); }); say(seen.join());
say(counts.flatMap((n) => [n, other[n - 1][0]]).join(), Array.from(counts, (n) => other[n - 1][0]).join(), Array.from({ length: 3 }, (_, i) => other[i][0]).join());
const table = new Map([["a", 1], ["b", 3], ["c", 2]]); let t = ""; table.forEach((v, k) => { t += k + other[v - 1][0] + ";"; }); say(t);
say([5, 3, 9, 1].sort((a, b) => { const x = other[(a + b) % 4]; return a - b + (x ? 0 : 0); }).join());

// Loops over Maps and Sets that go on in the middle, while entries come and go.
function walk(map, n) { let s = ""; for (const [k, v] of map) { s += k + v; if (k === "b") { map.delete("c"); map.set("z", other[n][0]); } } return s; }
say(walk(new Map([["a", 1], ["b", 2], ["c", 3], ["d", 4]]), 0), walk(new Map([["a", 1], ["b", 2], ["c", 3], ["d", 4]]), 2));
function walkSet(set, n) { let s = ""; for (const x of set) { s += x; if (x === 2) { set.add(other[n][0]); set.add(7); } } return s; }
say(walkSet(new Set([1, 2, 3]), 0), walkSet(new Set([1, 2, 3]), 2));

// A class whose fields get something else in the end.
class Node { constructor(v) { this.v = v; this.next = null; } add(n) { this.next = n; return n; } get size() { let c = 0; for (let n = this; n; n = n.next) c++; return c; } }
const head = new Node(1); head.add(new Node(2)).add(new Node(other[2][0])); let vs = ""; for (let n = head; n; n = n.next) vs += n.v + ","; say(vs, head.size);

// Dictionaries, JSON and text.
const words = {}; for (const w of ["b", "a", "b", "c", "b"]) words[w] = (words[w] || 0) + 1; say(JSON.stringify(words), words.zzz, Object.keys(words).join());
say("ÄÖÜß".toLowerCase(), "straße".toUpperCase(), "ΑΣ ΣΑ".toLowerCase(), "éà".toUpperCase(), "İ".toLowerCase().length);
const data = JSON.parse('{"a":[1,2,{"b":null}],"c":"x","d":-0.5}'); say(JSON.stringify(data), data.a[2].b, data.a[7], data.q);

// Recursion through both.
function fib(n, o) { return n < 2 ? n + (o[n] === undefined ? 0 : 0) : fib(n - 1, o) + fib(n - 2, o); }
say(fib(12, [1, 2]), fib(12, [1]), fib(12, []));
for (const l of log) console.log(l);
