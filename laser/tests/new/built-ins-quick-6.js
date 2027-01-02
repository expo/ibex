const out = [];
// 1. Function .call / .apply / custom props / prototype mutation / async/gen function protos!
function fnA(x) { return this.v + x; }
function fnB(x) { return this.v * x; }
async function fnAsync() { return 1; }
function* fnGen() { yield 2; }
fnB.call = function() { return "OWN_CALL"; }; // fnB has own .props -> MUST NOT hit OF_FUNCS!
const fns = [fnA, fnA, fnB, fnA];
let sum = 0;
for (let i = 0; i < 40; i++) {
  const f = fns[i & 3];
  const r = f.call({ v: 10 }, i);
  if (typeof r === "number") sum += r;
}
out.push("fn_sum:" + sum);
out.push("fnB_own:" + fnB.call({ v: 10 }, 1));
out.push("fnA_name_len:" + fnA.name + ":" + fnA.length);
out.push("async_proto:" + (Object.getPrototypeOf(fnAsync) === Object.getPrototypeOf(async function(){})));
out.push("gen_proto:" + (Object.getPrototypeOf(fnGen) === Object.getPrototypeOf(function*(){})));
// Mutate Function.prototype.call -> epoch invalidation!
const origCall = Function.prototype.call;
Function.prototype.call = function() { return "PROTO_MUT"; };
out.push("fnA_mut:" + fnA.call({ v: 10 }, 1));
Function.prototype.call = origCall;
out.push("fnA_restored:" + fnA.call({ v: 10 }, 5));

// 2. RegExp lastIndex fast path + mutating lastIndex
const re = /a/g;
const idxs = [];
for (let i = 0; i < 5; i++) { re.test("ababa"); idxs.push(re.lastIndex); }
re.lastIndex = 99;
idxs.push(re.lastIndex);
out.push("re_last:" + idxs.join(","));

// 3. DataView & TypedArray byteLength + detached buffer + own props + prototype getter override!
const buf = new ArrayBuffer(16);
const dv = new DataView(buf, 4, 8);
const u8 = new Uint8Array(buf);
const f64 = new Float64Array(buf);
const lens = [];
for (let i = 0; i < 20; i++) lens.push(dv.byteLength + u8.byteLength + f64.byteLength);
out.push("bl1:" + lens[19]);
Object.defineProperty(u8, "byteLength", { value: 777, configurable: true });
out.push("bl_own:" + u8.byteLength + ":" + dv.byteLength + ":" + f64.byteLength);
delete u8.byteLength;
// Detach buffer via structured/transfer if supported
if (typeof buf.transfer === "function") {
  const buf2 = buf.transfer();
  let dvDet = "NO_ERR"; try { dvDet = String(dv.byteLength); } catch (e) { dvDet = e.name; }
  out.push("bl_det:" + dvDet + ":" + u8.byteLength + ":" + buf2.byteLength);
} else {
  out.push("bl_det:SKIP");
}

// 4. Array.isArray on FORMED objects, arrays, G_ARRX, proxies, primitives
const formed = [];
for (let i = 0; i < 30; i++) formed.push({ a: i, b: i + 1 });
const arrx = [1, 2]; arrx.extra = 1;
const prxArr = new Proxy([1], {});
const prxObj = new Proxy({}, {});
const items = [formed[0], formed[15], [1, 2], arrx, prxArr, prxObj, null, undefined, 42, "str", true];
out.push("isArr:" + items.map(x => Array.isArray(x)).join(","));

// 5. push 1-arg, 2-arg, G_ARRX, and Array.prototype mutation
const p1 = [], p2 = [], px = []; px.tag = 1;
for (let i = 0; i < 30; i++) { p1.push(i); p2.push(i, i + 100); px.push(i); }
out.push("push:" + p1.length + ":" + p2.length + ":" + p2[59] + ":" + px.length + ":" + px.tag);

// 6. charAt (ASCII, non-ASCII, OOB, negative, NaN, float), Number.isSafeInteger, Math.round (-0, 0.49999999999999994, -0.5, NaN, Inf, >2^52)
const s = "Hello\u2603World";
out.push("charAt:" + [0, 4, 5, 6, -1, 99, 1.9, NaN].map(i => JSON.stringify(s.charAt(i))).join("|"));
out.push("isSafe:" + [0, -0, 1, -1, 9007199254740991, 9007199254740992, -9007199254740991, -9007199254740992, 1.5, NaN, Infinity, "1", null].map(x => Number.isSafeInteger(x)).join(","));
out.push("round:" + [0, -0, 0.49999999999999994, 0.5, -0.5, -0.5000000000000001, -0.49999999999999994, 2.5, -2.5, 4503599627370495.5, 4503599627370496, NaN, Infinity, -Infinity].map(x => { const r = Math.round(x); return Object.is(r, -0) ? "-0" : String(r); }).join(","));

console.log(out.join("\n"));
