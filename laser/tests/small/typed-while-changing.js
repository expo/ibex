// Methods of typed arrays whose arguments run code of the program, which gives the array a property in the middle.
const mk = () => new Int32Array([5, 1, 4, 2]); const odd = (t, x) => ({ valueOf() { t.extra = (t.extra || 0) + 1; return x } });
let t = mk(); t.fill(odd(t, 7), 1, odd(t, 3)); console.log(t);
t = mk(); t.set([odd(t, 9), 8], odd(t, 1)); console.log(t); t = mk(); console.log(t.slice(odd(t, 1), odd(t, 3)), t); t = mk(); t.copyWithin(odd(t, 0), odd(t, 2)); console.log(t);
t = mk(); console.log(t.with(odd(t, 1), odd(t, 6)), t); t = mk(); console.log(t.map((x) => { t.extra = x; return x * 2 }), t.filter((x) => { t.other = x; return x > 1 }), t);
t = mk(); t.sort((a, b) => { t.extra = 1; return a - b }); console.log(t, t.subarray(odd(t, 1), 3)); t = mk(); t[odd(t, 1)] = odd(t, 3); t[2] = odd(t, 11); console.log(t);
let l = [0, { valueOf() { l.length = 0; return 100 } }, 2]; const f = Float64Array.of(1, odd(t, 2.5), 3); console.log(f, t.indexOf(5, odd(t, 0)), t.includes(11, odd(t, -2)), t.join(odd(t, "")).length > 0);
