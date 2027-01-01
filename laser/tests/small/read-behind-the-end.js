// Reading behind the end of an array of numbers.
const at = (a, i) => a[i]; const l = [1.5, 2.5]; let s = 0; for (let i = 0; i < 3; i++) s += at(l, i); console.log(s); const x = at(l, 5); console.log(x, x === undefined, typeof x);
