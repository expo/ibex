// Heap 4000
// Also test `Error.prototype.toString` with a 536870885-char string!
const s = "a".repeat(536870885);
try {
  const r = Error.prototype.toString.call({ name: s, message: "hello" });
  console.log("err len:", r.length);
} catch (e) {
  console.log("err:", e.name);
}
