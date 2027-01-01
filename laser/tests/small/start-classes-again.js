// Classes that are made again in each turn of a loop, by a compiled program, which hands them to the interpreter: their objects have what they should, whatever the program does with forms.
const log = [];
function fields(n) { let s = 0; for (let i = 0; i < n; i++) { const C = class { x = 1; y = i; }; const o = new C(); s += o.x + (o.y === i) + (Object.getPrototypeOf(o) === C.prototype) + Object.keys(o).length; } return s; }
function methods(n) { let s = 0; for (let i = 0; i < n; i++) { class C { get() { return i; } static made = i; } class D extends C { get() { return super.get() + 1; } } s += new D().get() + new C().get() + D.made + (new D() instanceof C); } return s; }
function written(n) { let s = 0; for (let i = 0; i < n; i++) { const C = class { constructor(a) { this.a = a; this.b = [a]; if (i % 3 === 0) this.c = "c"; } }; const p = new C(i), q = new C(i + 1); s += p.a + q.b[0] + (p.c === q.c) + (p.constructor === C) + JSON.stringify(q).length; } return s; }
function functions(n) { let s = 0; for (let i = 0; i < n; i++) { function F(a) { this.a = a; this.z = i; } F.prototype.sum = function () { return this.a + this.z; }; s += new F(2).sum() + new F(3).sum(); } return s; }
function objects(n) { let s = 0; for (let i = 0; i < n; i++) { const o = JSON.parse('{"k' + i % 5 + '":' + i + ',"l":[1,{"m":2}]}'), q = { ...o, i }; s += q["k" + i % 5] + q.l[1].m + q.i + Object.keys(q).length; } return s; }
for (const f of [fields, methods, written, functions, objects]) for (const n of [1, 2, 3, 5, 8, 40, 700]) log.push(f.name + " " + n + " " + f(n));
console.log(log.join("\n"));
