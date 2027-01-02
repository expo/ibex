// Heap 4000
const s = "a".repeat(536870885);
const o = { name: s, message: "hi" };
try {
  Error.captureStackTrace(o);
  console.log("capture len:", o.stack.length);
} catch (e) {
  console.log("capture err:", e.name);
}
