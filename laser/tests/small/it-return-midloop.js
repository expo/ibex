// x (& was): s_it_close ignores non-G_ITREC iterators (plain arrays, Maps, Sets, strings),
// so adding a `return` method to a built-in iterator prototype mid-loop is never called on break.
const log = [];
for (const v of [1, 2, 3]) {
  log.push("arr:" + v);
  if (v === 2) {
    Object.getPrototypeOf([].values()).return = () => (log.push("arr-ret"), { done: true });
    break;
  }
}
delete Object.getPrototypeOf([].values()).return;

const m = new Map([["a", 1], ["b", 2]]);
for (const [k, v] of m) {
  log.push("map:" + k);
  if (v === 1) {
    Object.getPrototypeOf(m.entries()).return = () => (log.push("map-ret"), { done: true });
    break;
  }
}
delete Object.getPrototypeOf(m.entries()).return;

const s = new Set([10, 20]);
for (const v of s) {
  log.push("set:" + v);
  if (v === 10) {
    Object.getPrototypeOf(s.values()).return = () => (log.push("set-ret"), { done: true });
    break;
  }
}
delete Object.getPrototypeOf(s.values()).return;

for (const ch of "abc") {
  log.push("str:" + ch);
  if (ch === "b") {
    Object.getPrototypeOf(""[Symbol.iterator]()).return = () => (log.push("str-ret"), { done: true });
    break;
  }
}
delete Object.getPrototypeOf(""[Symbol.iterator]()).return;

console.log(log.join(","));
console.log("done");
