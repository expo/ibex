// Test `error_stack` unrooted `name` across `get(message)` — works on `e.stack` directly!
function churn() {
  for (let i = 0; i < 40; i++) ({ a: i, s: "tmp" + i });
}
const e = new Error("init");
Object.defineProperty(e, "name", {
  configurable: true,
  get() { return "LongFreshErrorName_" + "x".repeat(30); }
});
Object.defineProperty(e, "message", {
  configurable: true,
  get() { churn(); return "FreshMsg_" + "y".repeat(30); }
});
console.log(e.stack.split("\n")[0]);
