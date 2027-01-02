// What a program puts into plain objects later is in the notes of a training run even if it has no class at all. tools/noted.sh looks for these lines there:
//= ^place 0 [0-9]+ first 0 0 32 1 0 0 0 0\.5 49\.5 100$
//= ^place 0 [0-9]+ second 0 0 18 0 0 0 0 0 0 100$
//= ^place 0 [0-9]+ third 0 0 32 0 0 0 0 2 2 50$
//= ^place 0 [0-9]+ later 0 0 12 0 0 0 0 0 0 50$
//= ^place 0 [0-9]+ inner 0 0 2 0 0 0 0 0 0 51 [AO]:0:[0-9]+ [AO]:0:[0-9]+$
//= ^place 0 [0-9]+ _n 0 0 32 0 1 1 0 -0 7 4$
const list = []; for (let i = 0; i < 50; i++) { const o = { first: 1, second: null, third: 2 }; o.second = 'text' + i; o.first = i + 0.5; o.later = i % 2 === 0; list.push(o) }
let sum = 0; for (const o of list) sum += o.first + o.second.length + (o.later ? 1 : 0);
console.log(sum);
const tree = []; for (let i = 0; i < 25; i++) { const o = { inner: null }; if (i < 13) o.inner = { deep: i }; else o.inner = [i]; tree.push(o) } tree[3].inner = null;
console.log(JSON.stringify(tree));
const n = { _n: 7 }; n._n = NaN; n._n = -0; n._n = 3; console.log(Object.is(n._n, 3), n);
