// A property deleted from an object that is a dictionary or a literal without it
function drop(list) { for (const o of list) delete o.a; return list.map(o => 'a' in o); }
const d = {}; d['a'] = 1; d['x' + Math.floor(1)] = 2;
console.log(drop([{ b: 2 }, d]).join(), d.a, Object.keys(d).join());
const e = { a: 1, b: 2 }, g = {}; g['k' + [1].length] = 3; g.a = 4;
console.log(drop([e, g, { c: 1 }]).join(), e.a, g.a, Object.keys(e).join(), Object.keys(g).join());
