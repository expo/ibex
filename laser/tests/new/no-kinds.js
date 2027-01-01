// A compiled program that makes no objects of its own: all of them come from JSON.
const parse = JSON.parse;
const text = i => '{"k' + i % 3 + '":' + i + ',"a":' + i + ',"b":' + (i + 1) + ',"c":' + (i + 2) + ',"d":"t' + i + '"}';
function sum(o, n) { let s = 0; for (let i = 0; i < n; i++) { s += o.c; if (o.d === 't5') s = s + '!'; o.a = i; s += o.a; } return s; }
function put(o, x) { o.c = x; o.late = x + 1; o.b += 1; return o.b + o.c + o.late; }
let all = '';
for (let i = 0; i < 40; i++) { const o = parse(text(i)); all += sum(o, 3) + ' ' + put(o, i) + ' ' + sum(o, 2) + ' ' + JSON.stringify(o) + '\n'; }
console.log(all);
