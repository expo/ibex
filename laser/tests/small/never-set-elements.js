// Elements that were never set in everything that goes over arrays.
const a = new Array(4); let n = 0; a.forEach(() => { n++; }); console.log(n, a.length, a.map((x, i) => i).length, a.some(() => true), a.every(() => false), a.find((x, i) => i === 2), a.findIndex((x, i) => i === 2));
a[1] = 5; n = 0; a.forEach((x) => { n += x; }); console.log(n, a.filter(() => true).length, a.reduce((s, x) => s + x, 0), a);
const b = [1, , 3]; console.log(b.length, b.map((x) => x * 2), Object.keys(b).join(), 1 in b, b.indexOf(undefined), b.includes(undefined), JSON.stringify(b), b);
const c = new Array(3).fill(0).map((x, i) => i * i); console.log(c, c.reduce((s, x) => s + x));
const d = []; d[3] = 1; console.log(d.length, d, d.concat([, 2]).length);
for (const x of new Array(2)) console.log(x);
const e = Array.from({ length: 3 }, (x, i) => i); console.log(e); const g = [1, 2, 3]; g.length = 5; console.log(g, g.map((x) => x + 1));
