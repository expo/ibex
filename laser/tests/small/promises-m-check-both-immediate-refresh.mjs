// Test: `setImmediate(() => {})` has a `.refresh` method in `x` and `was`, whereas Node's Immediate has no `refresh` method (`undefined`).
const im = setImmediate(() => {});
console.log(typeof im.refresh);
clearImmediate(im);
