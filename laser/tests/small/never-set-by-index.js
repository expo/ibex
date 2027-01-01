// Elements that were never set because a later one was.
const a = []; a[3] = 1; console.log(a.length, 1 in a, a); let n = 0; a.forEach(() => n++); console.log(n, JSON.stringify(a), Object.keys(a).join());
