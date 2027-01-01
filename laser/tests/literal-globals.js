// Variables at the top that are set in one place, to something that is written there.
const seen = [];
function early() { return [typeof LATE, LATE, kindOf({ type: "early" })].join(); }
function kindOf(d) { switch (d.type) { case STRING: return 1; case ARRAY: return 2; case GROUP: return 3; default: return 0; } }
seen.push(early());
var LATE = "late", STRING = "string", ARRAY = "array", GROUP = "group", SIZE = 80, HALF = 0.5, MINUS = -1, ON = true, OFF = false, NOTHING = null, NAN = NaN, ZERO = -0, BIG = 4294967296;
seen.push(early());
const LEX = "lex", TWICE_ = "x";
let twice = "first";
var again = "one"; if (seen.length > 1) again = "two";
function lex() { try { return AFTER; } catch (e) { return e.constructor.name; } }
seen.push(lex());
const AFTER = "after";
seen.push(lex());
function setLater() { inner = "set inside"; count = 7; }
var inner, count;
function readInner() { return [inner, count, typeof inner, inner === "set inside", count === 7].join(); }
seen.push(readInner()); setLater(); seen.push(readInner());
function make(i) { const t = ["string", "array", "group", "line"][i % 4]; return { type: i % 3 ? t : (t + "!").slice(0, -1), n: i }; }
let sums = [0, 0, 0, 0];
for (let i = 0; i < 400; i++) sums[kindOf(make(i))]++;
console.log(seen.join(" | "), sums.join());
function numbers(x) { return [x + SIZE, x * HALF, x + MINUS, ON ? 1 : 2, OFF ? 1 : 2, NOTHING === null, NAN !== NAN, Object.is(ZERO, -0), 1 / ZERO, BIG + x, SIZE | 0, `${SIZE}${ON}${NOTHING}${ZERO}`].join(); }
for (let i = 0; i < 3; i++) console.log(numbers(i));
function texts(s) { return [LEX + s, LEX.length, LEX[1], s + LEX, LEX === s, TWICE_ + twice + again, { [LEX]: s }[LEX], typeof LEX].join(); }
console.log(texts("lex"), texts("a")); twice = "second"; console.log(texts("lex".slice(0, 3)));
// Functions in variables, which stay what they are, and one that is changed.
const add = (a, b) => a + b, pick = function (o) { return o.type; };
let change = (x) => x + 1;
function use(o, n) { return pick(o) + add(n, 1) + change(n) + (add === other ? "same" : "different") + add.length + pick.name; }
const other = add;
for (let i = 0; i < 3; i++) console.log(use({ type: "t" + i }, i));
change = (x) => x * 10; add.extra = "extra"; pick.extra = 5;
for (let i = 0; i < 3; i++) console.log(use({ type: "t" + i }, i), add.extra, pick.extra, other.extra);
// The way bundlers put modules off until they are needed.
var MODE, LEVEL, ready = 0, init = () => { if (ready) return; ready = 1; MODE = "strict"; LEVEL = 3; };
function mode() { return MODE === undefined ? "unset" : MODE === "strict" ? "strict " + LEVEL * 2 : "other"; }
console.log(mode()); init(); console.log(mode(), mode());
