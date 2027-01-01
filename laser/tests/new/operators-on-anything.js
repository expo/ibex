// Every operator on every kind of value where nothing is known about either, in functions that are called often.
const box = JSON.parse('{"l":[0,-1,1.5,3,4294967296,"","7","abc","0x1f"," 12 ",true,false,null]}');
const log = [];
class Money { constructor(n) { this.n = n; } valueOf() { log.push("v" + this.n); return this.n; } toString() { return "$" + this.n; } }
const all = [...box.l, undefined, NaN, -0, 1n, 0n, -5n, 123456789012345678901234567890n, Symbol("s"), new Money(4), new Money("9"), [2], {}, null];
box.all = all;
const ops = {
  sub: (a, b) => a - b, mul: (a, b) => a * b, div: (a, b) => a / b, mod: (a, b) => a % b, pow: (a, b) => (typeof b === "bigint" && b > 100n || typeof b === "number" && b > 1e6) ? "big" : a ** b,
  and: (a, b) => a & b, or: (a, b) => a | b, xor: (a, b) => a ^ b, shl: (a, b) => (typeof b === "bigint" && (b > 100n || b < -100n)) ? "big" : a << b, shr: (a, b) => a >> b, ushr: (a, b) => a >>> b,
  add: (a, b) => a + b, lt: (a, b) => a < b, le: (a, b) => a <= b, gt: (a, b) => a > b, ge: (a, b) => a >= b, eq: (a, b) => a == b, seq: (a, b) => a === b,
};
const one = { neg: a => -a, plus: a => +a, bitnot: a => ~a, inc: a => { a++; return a; }, dec: a => { let b = a--; return [typeof b, a]; }, not: a => !a, text: a => `${a}` };
box.ops = ops; box.one = one;
function say(x) { return typeof x === "bigint" ? x + "n" : Object.is(x, -0) ? "-0" : typeof x === "string" ? JSON.stringify(x) : Array.isArray(x) ? x.map(say).join("/") : String(x); }
let h = 0, lines = [];
function run(quiet) {
  for (const name in box.ops) {
    const f = box.ops[name]; let l = [];
    for (let i = 0; i < box.all.length; i++) for (let j = 0; j < box.all.length; j++) {
      let r; try { r = say(f(box.all[i], box.all[j])); } catch (e) { r = e.constructor.name + (quiet || name === "pow" ? "" : ":" + e.message.slice(0, 30)); }
      l.push(r);
    }
    if (!quiet) lines.push(name + " " + l.join(" ")); else for (const s of l) for (let k = 0; k < s.length; k++) h = (h * 31 + s.charCodeAt(k)) | 0;
  }
  for (const name in box.one) { const f = box.one[name]; const l = []; for (const v of box.all) { try { l.push(say(f(v))); } catch (e) { l.push(e.constructor.name); } } if (!quiet) lines.push(name + " " + l.join(" ")); else h = (h * 31 + l.join().length) | 0; }
}
run(false); for (const l of lines) { let k = 0; for (let i = 0; i < l.length; i++) k = (k * 31 + l.charCodeAt(i)) | 0; console.log(l.slice(0, 150), l.length, k); }
for (let i = 0; i < 20; i++) run(true);
console.log(h, log.length);

// Places in texts and arrays that are there and that are not.
function at(o, i) { return o[i]; }
box.at = at;
const texts = ["hello", "", "h\u00e9llo \u4e2d\u6587", "x".repeat(40)], places = [0, 1, 4, 5, 39, 40, -1, 1.5, NaN, -0, 1e10, 4294967295, 4294967294, "1", "01", "length", "nothing", true, null];
for (const s of texts) console.log(places.map(p => String(box.at(s, p))).join("|"));
const gaps = new Array(5); gaps[2] = "two"; const mixed = JSON.parse('[1,"a",null,{"b":2}]'); const more = [1, 2, 3]; more.name = "named"; more[-1] = "minus";
for (const a of [gaps, mixed, more, Object.freeze([7, 8]), new Uint8Array([5, 6])]) console.log(places.map(p => String(box.at(a, p))).join("|"));
function count(l, s) { let n = 0; for (let i = 0; i < l.length + 3; i++) { if (l[i] === undefined) n++; if (s[i] === undefined) n += 100; } return n; }
box.count = count; let n = 0; for (let i = 0; i < 3000; i++) n += box.count(gaps, texts[i % 4]); console.log(n);

// A hash of big integers, in an object that starts out as something else.
class Board { constructor() { this.hash = 0; this.squares = new Array(16); } set(i, p) { this.squares[i] = p; this.hash ^= KEYS[i][p]; } turn() { this.hash ^= SIDE; } }
const SIDE = 0x9d39247e33776d41n, KEYS = Array.from({ length: 16 }, (_, i) => ({ a: BigInt(i) * 0x2af7398005aaa5c7n, b: BigInt(i * 7) << 40n }));
const boards = []; for (let i = 0; i < 50; i++) { const b = new Board(); b.hash = 0n; for (let k = 0; k < 16; k += 1 + i % 3) b.set(k, k & 1 ? "a" : "b"); b.turn(); boards.push(b); }
console.log(boards.reduce((x, b) => x ^ b.hash, 0n), boards.filter(b => b.squares[3] === undefined).length);

// Something new on what everything inherits from is seen everywhere.
Array.prototype[7] = "seven"; console.log(box.at(gaps, 7), box.at(gaps, 0), box.at(more, 7), box.count(gaps, "abc")); delete Array.prototype[7];
String.prototype[9] = "nine"; console.log(box.at("abc", 9), box.at("abc", 8), box.at("abc", 1), box.count(gaps, "abcdefghi")); delete String.prototype[9]; console.log(box.at("abc", 9), box.at(gaps, 7));
// Zero is no more true as a big integer than as a number.
box.truth = [a => a ? "yes" : "no", a => !a, a => a && "and", a => a || "or", a => { if (a) return 1; return 0; }, a => typeof a === "bigint" ? (a ? "big" : "none") : "other"];
console.log([0n, 1n, -1n, "", "0", 0, {}, null].map(v => box.truth.map(f => say(f(v))).join()).join(" "));
