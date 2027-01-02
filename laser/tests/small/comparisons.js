const out = [];
const log = (s) => out.push(String(s));

// 1. Strict equality (both var===var and var===const for JSEQ/JSNE/JSEQK/JSNEK)
function testEq(a, b) {
  let r = 0;
  if (a === b) r |= 1;
  if (a !== b) r |= 2;
  if (a === "hello") r |= 4;
  if (a !== "hello") r |= 8;
  if (a === "abcdefghij") r |= 16;
  if (a !== "abcdefghij") r |= 32;
  if (a === 0) r |= 64;
  if (a !== 0) r |= 128;
  if (a === null) r |= 256;
  if (a === undefined) r |= 512;
  if (a === "αβγ") r |= 1024;
  if (a !== "αβγ") r |= 2048;
  return r;
}
const s1 = "hel" + "lo";
const s2 = "hell" + "x";
const s3 = "abcde" + "fghij";
const s4 = "abcde" + "fghix";
const u1 = "αβ" + "γ";
const u2 = "αβ" + "δ";
const u3 = "αβγδ" + "εζηθ";
const u4 = "αβγδ" + "εζηθ";
const u5 = "αβγδ" + "εζηι";
const bi1 = BigInt("123456789012345678901234567890");
const bi2 = BigInt("123456789012345678901234567890");
const bi3 = BigInt("123456789012345678901234567891");
const obj1 = { a: 1 }, obj2 = { a: 1 };
const cases = [
  [NaN, NaN], [0, -0], [-0, 0], [0, 1], [1, "1"],
  [s1, "hello"], [s1, s2], [s3, "abcdefghij"], [s3, s4],
  [u1, "αβγ"], [u1, u2], [u3, u4], [u3, u5],
  [bi1, bi2], [bi1, bi3], [1n, 1n], [1n, 2n], [1n, 1],
  [null, null], [undefined, undefined], [null, undefined],
  [true, true], [true, false], [obj1, obj1], [obj1, obj2],
  [Symbol.for("k"), Symbol.for("k")], [Symbol("k"), Symbol("k")],
];
for (let i = 0; i < cases.length; i++) log(`eq${i}:${testEq(cases[i][0], cases[i][1])}`);

// Check NaN constant comparison too
let nanRes = 0;
if (NaN === NaN) nanRes |= 1;
if (NaN !== NaN) nanRes |= 2;
const xNan = Number("x");
if (xNan === NaN) nanRes |= 4;
if (xNan !== NaN) nanRes |= 8;
log("nan:" + nanRes);

// 2. TYPEOF including Proxy over object AND Proxy over function (must NOT poison TYPEOF[G_PROXY]!)
const pObj = new Proxy({}, {});
const pFn = new Proxy(function() {}, {});
const pObj2 = new Proxy({ x: 1 }, {});
const pFn2 = new Proxy(() => 2, {});
const tv = [
  0, NaN, true, false, undefined, null, "", "abc", "αβγ",
  Symbol("s"), 123n, {}, { a: 1, b: 2 }, [1, 2],
  function() {}, () => 1, Math.sin, (function(){}).bind(null),
  pObj, pFn, pObj2, pFn2, pObj, pFn
];
for (let i = 0; i < tv.length; i++) log(`to${i}:${typeof tv[i]}`);

// 3. GGET / CGET / CGETT with growing strings & aliasing (must preserve snapshot semantics!)
let gStr = "a".repeat(120);
const gSnap = gStr;
gStr += "b".repeat(50);
log("gstr:" + gSnap.length + ":" + gStr.length + ":" + (gSnap[119] === "a") + ":" + (gStr[120] === "b"));

function closureGrow() {
  let cStr = "c".repeat(120);
  const read = () => cStr;
  const s1 = read();
  cStr += "d".repeat(60);
  const s2 = read();
  return s1.length + ":" + s2.length + ":" + (s1[119] === "c") + ":" + (s2[120] === "d");
}
log("cstr:" + closureGrow());

// TDZ on GGET and CGETT
try {
  const f = () => tdzC;
  let res = f();
  let tdzC = 1;
  log("tdz:" + res);
} catch (e) {
  log("tdz:" + e.name);
}

// 4. INC with numbers, floats, BigInt, string, object, throwing valueOf
function incCases() {
  let a = 5; a++;
  let b = 1.5; b--;
  let c = 10n; c++;
  let d = "41"; d++;
  let e = { valueOf() { return 99; } }; e++;
  let err = "none";
  try { let f = { valueOf() { throw new RangeError("inc-err"); } }; f++; } catch (ex) { err = ex.name + ":" + ex.message; }
  return `${a},${b},${c},${d},${e},${err}`;
}
log("inc:" + incCases());

// 5. OBJN across heavy allocation (forces bump-alloc miss into SLOW(OBJN))
let objSum = 0;
for (let i = 0; i < 5000; i++) {
  const o = { a: i, b: i + 1, c: i + 2, d: i + 3 };
  objSum += o.a + o.d;
}
log("objn:" + objSum);

for (const l of out) console.log(l);
