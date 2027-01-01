// A class has what every function has, also where it is only one of several things that a value can be.
class New { static s = 1; static toString() { return "New!"; } constructor(a) { this.a = a; } }
class Two extends New { static t = 2; static bind = 5; }
class Bare { }
function show(x) { return [typeof x.call, typeof x.apply, typeof x.bind, typeof x.toString, typeof x.hasOwnProperty, x.s, x.t, typeof x.name, x.length].join(); }
const l = [{ s: 1 }, New, Two, Bare, () => 1, { call: 1, s: 2 }];
for (const x of l) console.log(show(x));
function name(x) { return typeof x.call; }
for (const x of [New, Bare, { s: 1 }]) console.log(name(x));
console.log(typeof New.call, typeof Bare.apply, typeof Two.bind, String(New), String(Two), New.call === Function.prototype.call, Bare.toString === Function.prototype.toString);
const made = Reflect.construct.call(null, New, [4]); console.log(made.a);
const B = Bare.bind(null); console.log(new B() instanceof Bare, l.map(x => x.apply === Function.prototype.apply).join());
