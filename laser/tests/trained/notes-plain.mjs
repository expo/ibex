// Plain objects in a program without a class: what is put into them later than they are made. In training each place got one kind of value, and here it gets others.
const M = 1;
const pick = (i, ...xs) => xs[(i * M) % xs.length];
const show = (x) => typeof x === 'object' && x !== null ? JSON.stringify(x) : typeof x === 'bigint' ? x + 'n' : Object.is(x, -0) ? '-0' : String(x);
function fill(i) { const o = { num: 1, text: null, flag: false, inner: null }; o.num = pick(i, i, i + 0.5, -0, NaN, 'n' + i, 2 ** 40, 7n); o.text = pick(i, 't' + i, 'ü' + i, null, i, '日本' + i); o.flag = pick(i, i % 2 === 0, undefined, 0); o.inner = pick(i, { deep: i }, [i], { other: i }, null, 'none'); return o }
const all = []; for (let i = 0; i < 120; i++) all.push(fill(i));
let sum = 0, text = ''; for (const o of all) { if (typeof o.num === 'number' && o.num === o.num) sum += o.num; text += show(o.num) + show(o.text) + show(o.flag) + show(o.inner) + ' ' }
console.log(sum, text);
const more = {}; for (let i = 0; i < 40; i++) { more['k' + i % 7] = pick(i, i, 'x' + i, null); if (M > 1 && i > 30) delete more['k' + i % 5] } console.log(show(more));
const count = { a: 0, b: 0 }; for (const o of all) { if (o.flag) count.a += 1; else count.b = count.b + (M > 1 ? 0.5 : 1) } console.log(show(count));
const names = Object.keys(all[5]).concat(Object.keys(Object.assign({}, all[7], M > 1 ? { added: 1 } : {}))); console.log(names.join(' '));
