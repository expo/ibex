// flags: --max-heap-mb=64
// A built-in function that the compiler does not know by name, and callbacks that come in another form than training saw: what they leave behind is collected meanwhile.
const big = []; for (let i = 0; i < 2000; i++) big.push(i);
const odd = []; for (let i = 0; i < 2000; i++) odd.push(i % 3 ? i : 'x' + i);
const name = ['forEach', 'map', 'filter', 'some', 'every', 'find', 'findIndex', 'findLast', 'flatMap'];
const much = (x) => { const l = new Array(6000).fill(x); l[7] = l; return l[5999] === x ? l.length : 0 };
let t = 0;
const run = (list, how, f) => list[how](f);
for (const n of name) { run(big, n, (x) => { t += much(x); return n === 'every' }); console.log(n, t) }
for (const n of name) { run(odd, n, (x) => { t += much(x); return n === 'every' }); console.log(n, t) }
run(big, 'reduce', (a, x) => { t += much(x); return a }); console.log(t);
run(odd, 'sort', (a, b) => { if (!much(a)) t = -1; return String(a) < String(b) ? -1 : String(a) > String(b) ? 1 : 0 }); console.log(t > 0, odd[0], odd[1999]);
console.log(Array.from({ length: 2000 }, (x, i) => much(i)).length);
console.log(Object.keys(Object.groupBy(big, (x) => much(x) + x % 3)).join());
console.log('a'.repeat(2000).replace(/a/g, (x) => { t += much(x); return '' }).length);
new Set(big).forEach((x) => { t += much(x) }); console.log(t);
