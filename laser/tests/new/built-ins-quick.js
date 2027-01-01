// Comprehensive edge tests for Laser S v8d (quick, quick_map, enter_via)
// 1. Math.min / Math.max (2-arg, 3-arg, equal operands, +/-0, NaN, Infinity, non-numbers)
const zn = -0, zp = +0;
console.log("min2:", Object.is(Math.min(zp, zn), zn), Object.is(Math.min(zn, zp), zn), Object.is(Math.min(zp, zp), zp), Math.min(5, 5), Number.isNaN(Math.min(NaN, 1)), Number.isNaN(Math.min(1, NaN)), Math.min("2", 3));
console.log("max2:", Object.is(Math.max(zp, zn), zp), Object.is(Math.max(zn, zp), zp), Object.is(Math.max(zn, zn), zn), Math.max(5, 5), Number.isNaN(Math.max(NaN, 1)), Number.isNaN(Math.max(1, NaN)), Math.max("5", 3));
console.log("min3:", Object.is(Math.min(1, zp, zn), zn), Object.is(Math.min(zn, 1, zp), zn), Math.min(3, 1, 2), Math.min(2, 2, 2), Number.isNaN(Math.min(1, NaN, 2)), Math.min(1, "0", 2));
console.log("max3:", Object.is(Math.max(-1, zn, zp), zp), Object.is(Math.max(zp, -1, zn), zp), Math.max(3, 1, 2), Math.max(2, 2, 2), Number.isNaN(Math.max(1, 2, NaN)), Math.max(1, "9", 2));

// 2. Math.floor, Math.round, Math.clz32, Number.isSafeInteger
console.log("floor:", Math.floor(3.9), Math.floor(-3.1), Object.is(Math.floor(-0), -0), Number.isNaN(Math.floor(NaN)), Math.floor(Infinity));
console.log("round:", Math.round(0.5), Math.round(0.49999999999999994), Object.is(Math.round(-0.5), -0), Object.is(Math.round(-0.1), -0), Object.is(Math.round(0), 0), Object.is(Math.round(-0), -0), Math.round(-0.5000000000000001), Math.round(4503599627370496), Math.round(-4503599627370497), Number.isNaN(Math.round(NaN)));
console.log("clz32:", Math.clz32(0), Math.clz32(1), Math.clz32(0x80000000), Math.clz32(-1), Math.clz32(NaN), Math.clz32(Infinity), Math.clz32(1000));
console.log("issafe:", Number.isSafeInteger(0), Number.isSafeInteger(-0), Number.isSafeInteger(9007199254740991), Number.isSafeInteger(9007199254740992), Number.isSafeInteger(-9007199254740991), Number.isSafeInteger(-9007199254740992), Number.isSafeInteger(1.5), Number.isSafeInteger(NaN), Number.isSafeInteger(Infinity), Number.isSafeInteger("1"));

// 3. String.prototype.charAt
console.log("charAt:", "abc".charAt(0), "abc".charAt(1), "abc".charAt(5) === "", "abc".charAt(-1) === "", "abc".charAt(NaN), "héllo".charAt(1), "😀a".charAt(0).charCodeAt(0));

// 4. Array.isArray on FORMED objects + G_ARR + G_ARRX + Proxy + primitives
const f1 = { a: 1, b: 2 };
const f2 = { x: 1, y: 2, z: 3 };
const arrx = [1, 2]; arrx.extra = 9;
console.log("isArr:", Array.isArray([]), Array.isArray(arrx), Array.isArray(f1), Array.isArray(f2), Array.isArray(new Proxy([], {})), Array.isArray(new Proxy({}, {})), Array.isArray(null), Array.isArray(undefined), Array.isArray("a"));

// 5. 2-arg Array.prototype.push
const pa = [1];
console.log("push2:", pa.push(2, 3), pa.push(4, 5), pa.join(","));

// 6. DataView setUint8 + TypedArray byteLength (all 12 TA kinds + detached)
const ab = new ArrayBuffer(16);
const dv = new DataView(ab);
dv.setUint8(0, 255); dv.setUint8(1, 257); dv.setUint8(2, -1); dv.setUint8(3, NaN);
console.log("dv:", dv.getUint8(0), dv.getUint8(1), dv.getUint8(2), dv.getUint8(3), dv.byteLength);
const tas = [new Int8Array(ab), new Uint8Array(ab), new Uint8ClampedArray(ab), new Int16Array(ab), new Uint16Array(ab), new Int32Array(ab), new Uint32Array(ab), new Float32Array(ab), new Float64Array(ab), new BigInt64Array(ab), new BigUint64Array(ab), new Float16Array(ab)];
console.log("tabytes:", tas.map(t => t.byteLength).join(","));
const ab2 = new ArrayBuffer(8);
const u8 = new Uint8Array(ab2);
const dv2 = new DataView(ab2);
ab2.transfer();
let dvErr = "none";
try { dv2.byteLength; } catch (e) { dvErr = e.name; }
console.log("detached:", u8.byteLength, dvErr);

// 7. Map / Set get, has, set (small cap <= 8 and large cap > 8, -0/+0, NaN, empty string, long strings, UTF-16, BigInt, objects, missing args)
const m = new Map();
m.set(-0, "zero");
m.set(NaN, "nan");
m.set("", "empty");
m.set("short", 1);
m.set("a_much_longer_string_key_1234567890", 2);
m.set("héllo_utf16_😀", 3);
m.set(123n, "big");
const objKey = { id: 1 };
m.set(objKey, "obj");
m.set(undefined, "undef");
console.log("map_sm:", m.get(0), m.get(-0), m.get(NaN), m.get(""), m.get("short"), m.get("a_much_longer_" + "string_key_1234567890"), m.get("héllo_utf16_😀"), m.get(123n), m.get(objKey), m.get(), m.has(0), m.has("nope"), m.has(123n), m.has(456n));
// Grow past cap > 8 to hash table
for (let i = 0; i < 40; i++) {
  m.set("key_" + i, i * 10);
  m.set(i + 100, i * 100);
}
// Overwrite existing keys in hash table
m.set("key_7", 777);
m.set(107, 10700);
console.log("map_lg:", m.get("key_" + 7), m.get(107), m.get("key_" + 39), m.get(139), m.get("missing"), m.get(999), m.has("key_" + 0), m.has(123n), m.get(123n), m.size);
const st = new Set(["", "abc", "long_string_key_0123456789", -0, NaN, 42n]);
for (let i = 0; i < 20; i++) st.add("s_" + i);
console.log("set:", st.has(0), st.has(NaN), st.has(""), st.has("long_string_" + "key_0123456789"), st.has(42n), st.has("s_" + 19), st.has("nope"), st.has());

// 8. Function.prototype.call & Function.prototype.apply (JS functions, classes, holes, many args, getters, this binding, non-array, hasOwnProperty.call)
function addThis(a, b, c) { return (this ? this.base : 0) + (a || 0) + (b || 0) + (c || 0); }
console.log("call:", addThis.call({ base: 100 }, 1, 2, 3), addThis.call({ base: 10 }), addThis.call());
console.log("apply:", addThis.apply({ base: 200 }, [4, 5, 6]), addThis.apply({ base: 20 }, []), addThis.apply({ base: 30 }, [1, , 3]), addThis.apply({ base: 40 }, null));
function sumMany() { let s = 0; for (let i = 0; i < arguments.length; i++) s += arguments[i]; return s; }
const bigArgs = [];
for (let i = 1; i <= 200; i++) bigArgs.push(i);
console.log("apply_many:", sumMany.apply(null, bigArgs));
class C { constructor(x) { this.x = x; } }
let clsErr = "none";
try { C.call({}, 1); } catch (e) { clsErr = e.name; }
let clsAppErr = "none";
try { C.apply({}, [1]); } catch (e) { clsAppErr = e.name; }
console.log("cls_err:", clsErr, clsAppErr);

// 9. Object.prototype.hasOwnProperty.call on FORMED, G_OBJ, proto prop, private-like string, deleted prop
const hop = Object.prototype.hasOwnProperty;
const hoObj = { a: 1, b: 2 };
const hoDict = {}; for (let i = 0; i < 20; i++) hoDict["p" + i] = i;
console.log("hop:", hop.call(hoObj, "a"), hop.call(hoObj, "toString"), hop.call(hoObj, "z"), hop.call(hoDict, "p5"), hop.call(hoDict, "toString"), hop.call(hoDict, "nope"), hop.call([1, 2], "0"), hop.call([1, 2], "length"));
