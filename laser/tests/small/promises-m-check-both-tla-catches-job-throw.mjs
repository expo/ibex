// Ends with 1
// An uncaught exception thrown in a timer, microtask, nextTick, or unhandled rejection during a top-level `await`
// must terminate the program as an uncaught exception — NOT be caught by a `try/catch` surrounding the top-level `await`!
try {
  queueMicrotask(() => { throw new Error("from-microtask"); });
  await new Promise(() => {});
} catch (e) {
  console.log("wrongly caught:", e.message);
}
console.log("wrongly continued");
