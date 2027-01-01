// Test: `clearTimeout` cancels `setImmediate` and `clearImmediate` cancels `setTimeout`
const log = [];
const im = setImmediate(() => log.push("im"));
clearTimeout(im);
const to = setTimeout(() => log.push("to"), 10);
clearImmediate(to);
setTimeout(() => console.log(log.join(",") || "none"), 40);
