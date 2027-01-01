// what a mapper made, for an output whose trap comes from a getter
let junk = [];
function C() { return new Proxy({}, { get defineProperty() { for (let i = 0; i < 50; i++) junk[i] = { i, v: "z" + i }; return (t, k, d) => { t[k] = d.value; return true; }; } }); }
const r = Array.from.call(C, new Set([1, 2, 3]), x => ({ v: "v" + x }));
console.log(r[0].v, r[1].v, r[2].v, r.length); console.log("end");
