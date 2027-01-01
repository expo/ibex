// Big integers are the same if they are the same number, also for compiled code, which knows nothing about them.
function eq(a, b) { return a === b; }
function ne(a, b) { return a !== b; }
function loose(a, b) { return a == b; }
function pick(x) { switch (x) { case 1n: return "one"; case 0x10n: return "sixteen"; case "t": return "text"; case null: return "null"; default: return "other"; } }
function has(l, x) { let n = 0; for (let i = 0; i < l.length; i++) if (l[i] === x) n++; return n; }
function branch(a, b) { if (a === b) return "same"; return "not"; }
function obj(a, b) { return typeof a === "bigint" && typeof b === "bigint" ? a === b : "-"; }
// Nothing here makes a big integer while the program runs: all of these are written in it.
console.log(eq(16n, 0x10n), eq(16n, 1_6n), ne(16n, 0b10000n), eq(16n, 17n), pick(16n), pick(1n), branch(16n, 0o20n));
const a = BigInt("123456789012345678901234567890"), b = BigInt("123456789012345678901234567890");
const l = [1n, BigInt(1), 1, "1", null, undefined, a, b, -a, {}, true, NaN, 0n, -0n];
for (const x of l) console.log(String(x), l.map((y) => +eq(x, y)).join(""), l.map((y) => +ne(x, y)).join(""), l.map((y) => +loose(x, y)).join(""), l.map((y) => obj(x, y)).join(), has(l, x), pick(x), l.indexOf(x), l.includes(x));
let s = 0n, n = 0; for (let i = 0; i < 100; i++) { s += 1n; if (eq(s, BigInt(i + 1))) n++; if (branch(s, a) === "same") n = -1; } console.log(n, eq(s, 100n));
console.log(eq("1", 1n), eq(1n, "1"), eq(1, 1n), eq("x".repeat(3), "xxx"), eq(l, l), eq(null, undefined), eq(0, -0));
