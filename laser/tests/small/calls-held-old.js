// A function that the program uses as a class, and what is made of it for a `new.target` that nobody knows when it is compiled: until the constructor is done, only the engine has the new object.
const junk = []; function churn(n = 60) { let last; for (let i = 0; i < n; i++) { last = { i, s: 'x' + i }; junk[i & 31] = last; } return last; }
function Old(n) { this.n = { n }; this.k = n + 1; churn(); }
Old.prototype.size = function () { return this.n.n + this.k; };
function Plain(n) { this.m = n; this.t = 't' + n; churn(); }
Plain.prototype.text = function () { return this.t + this.m; };
function work(n) { let s = 0; for (let i = 0; i < n; i++) { s += new Old(i & 15).size(); s += new Plain(i & 7).text().length; } return s; }
console.log(work(400));
class Known extends Old { constructor(n) { super(n + 1); churn(); } more() { return this.size() * 2; } }
let sum = 0; for (let i = 0; i < 100; i++) sum += new Known(i & 15).more(); console.log(sum);
function Other() { } Other.prototype = { own() { return 'own' + this.k; } };
for (let k = 0; k < 4; k++) { const x = Reflect.construct(Old, [k], Other); console.log(JSON.stringify(x), x.own(), x instanceof Old, x instanceof Other); }
for (let k = 0; k < 4; k++) { const x = Reflect.construct(Plain, [k], class extends Plain { more() { return 'more' + this.t; } }); console.log(JSON.stringify(x), x.more(), x.text()); }
const above = (C, k) => { class T extends C { more() { return this.k + this.m + k; } } return T; };
for (const C of [Old, Plain]) for (let k = 0; k < 3; k++) { const T = above(C, k), t = new T(5 + k); console.log(C.name, k, JSON.stringify(t), t.more(), t instanceof T); }
