// What `slice` and `splice` make is as long as was asked for, even if the array has become shorter meanwhile.
const a = [11, 22, 33, 44], b = a.slice({ valueOf() { a.length = 1; return 0; } }); console.log(b.length, b[0], 1 in b, 3 in b, b);
const c = [1, 2, 3, 4], d = c.slice(1, { valueOf() { c.length = 0; return 4; } }); console.log(d.length, 0 in d, 2 in d);
const e = [1, 2, 3, 4], f = e.slice(1, { valueOf() { e.length = 2; return 4; } }); console.log(f.length, f[0], 1 in f, 2 in f);
const g = ["a", "b", "c"], h = g.splice(0, { valueOf() { g.length = 1; return 3; } }); console.log(h.length, h[0], 1 in h, g.length);
const i = [1, 2, 3], j = i.slice(0, { valueOf() { i.push(4, 5); return 5; } }); console.log(j.length, j.join());
const k = [1, 2, 3], l = k.slice(2, 1); console.log(l.length);
