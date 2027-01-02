// Heap 4000
const s = "a".repeat(536870885);
const f = function () {};
Object.defineProperty(f, "name", { value: s });
try {
  const b = f.bind(null);
  console.log("bind succeeded", b.name.length);
} catch (e) {
  console.log("bind threw:", e.name);
}
