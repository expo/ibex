// Test: `t.hasRef()` after `clearTimeout(t)` (and after `t` fires) returns `false` in `x` instead of `true`!
const t = setTimeout(() => {}, 100);
clearTimeout(t);
console.log(t.hasRef());
