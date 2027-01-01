// Zero keeps its sign through loops, integers and arrays.
const z = (n) => { let r = 0; for (let i = 0; i < n; i++) r = r * -1; return r }; const v = z(3); console.log(Object.is(v, -0), 1 / v, v);
const m = (a, b) => (a | 0) * (b | 0); console.log(1 / m(0, -5), Object.is(m(0, -5), -0), [m(0, -5)]);
