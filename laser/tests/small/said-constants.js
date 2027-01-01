// Constants whose comparison the Laser S compiler can answer by itself, which it refuses.
const show = (...l) => console.log(JSON.stringify(l));
const a = [1, 2, 3], ten = [10, 10], none = [];
a[4294967296] = 0.5; show(a.length, a[4294967296], a[4294967295], a);
show(ten.indexOf(-1), ten.indexOf(10), ten.includes(-1), ten.lastIndexOf(-1), none.indexOf(-1), [-1].indexOf(-1), [0].indexOf(-0), [0].includes(-0));
const minus = -1, at = (l, x) => l.indexOf(x);
show(at(ten, minus), at([minus], minus), minus === -1, [minus][0] === minus);
// A comparison that sorts something itself, and one that sorts the same way.
const deep = (l, d) => l.slice().sort((x, y) => (d > 0 ? deep([y, x], d - 1)[0] - deep([x, y], d - 1)[1] : x - y) || x - y);
show(deep([3, 1, 2], 0), deep([3, 1, 2, 9, 4], 2));
const words = [["b", "a"], ["a", "c"], ["a", "b"]]; show(words.sort((x, y) => (x.sort()[0] + x[1] < y.sort()[0] + y[1] ? -1 : 1)));
