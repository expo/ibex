// A test on an object that was passed because of one property says nothing about another one, if the object can be anything.
const getters = { count: () => 1, flag: () => 2, late: () => 3, table: { a: 7 } };
const all = (m) => [m.count, m.flag, m.late, m.table && m.table.a, typeof m.other].join();
const plain = { count: "plain", table: { a: "p" } }, other = { count: 5, table: null, other: 1 }, third = { flag: "f", late: null };
const any = JSON.parse('[{"count":1,"flag":2},{"late":3},{"count":[1],"table":{"a":1}},{"other":false,"count":null}]');
const l = [getters, plain, other, third, ...any, "text", 5, new Proxy(plain, {}), Object.create(getters)];
let t = 0; for (let i = 0; i < 300; i++) { const s = all(l[i % l.length]).replace(/\(?\w*\)? => \w+|function.*?\}/g, "fn"); t = (t * 31 + s.length) | 0; if (i < l.length) console.log(s); }
console.log(t);
function two(o) { const a = o.count; const b = o.flag; const c = o.count; return `${typeof a} ${typeof b} ${typeof c} ${o.late === undefined}`; }
function loop(o, n) { let s = ""; for (let i = 0; i < n; i++) { s += typeof o.count + (o.flag === undefined ? "-" : "+") + (o.table ? o.table.a : "n"); } return s; }
for (const o of l) { let r; for (let i = 0; i < 40; i++) r = two(o) + loop(o, 3); console.log(r); }
