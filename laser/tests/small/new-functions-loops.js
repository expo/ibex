// The same in recursive functions and loops, and callbacks that nobody keeps.
function outer(n) { function inner(x) { return x + 1 } if (n > 0) { const o = outer(n - 1); return [inner, o[0] === inner, inner === inner] } return [inner, false, true] }
const r = outer(2); console.log(r[1], r[2], r[0](1), outer(0)[0] === outer(0)[0]);
let last = null, same = 0; for (let i = 0; i < 5; i++) { const g = function () { return i > 9 }; const h = () => 7; if (last === h) same++; last = h; if (g()) same += 100 } console.log(same);
console.log([1, 2, 3].map((x) => x + 1).filter((x) => x > 2).reduce((s, x) => s + x, 0), "a-b".replace(/-/, () => "+"), [3, 1, 2].sort((a, b) => a - b));
