// A parent that gives another object, so that the interpreter goes on with a constructor and sets fields of the class that nobody has seen.
class A { constructor(o) { this.a = 1; if (o) return o } } class B extends A { x = Object.keys(this).join("+"); constructor(o) { super(o); this.b = 2 } s() {} }
const o = { z: 1 }; const b = new B(o); console.log(b === o, new B(null), Object.keys(new B({ q: 1 })).join());
// A method of a parent that the program replaces, called through super.
class Base { hi() { return "old"; } } class Sub extends Base { hi() { return "sub " + super.hi(); } } class Pure extends Base {}
Base.prototype.hi = () => "new"; console.log(new Sub().hi(), new Pure().hi());
// Another prototype is no property, also if another class has a field with that name.
const P = { up: 1 }, by = (o, v) => { o.__proto__ = v; return o }; class C { constructor(v) { this.own = 5; if (v) this.__proto__ = v } } class F { __proto__ = 5 }
console.log(new C(P).up, Object.keys(new F).join(), new F().__proto__, Object.keys(by({ own: 1 }, 5)).join());
// What a class has from the start cannot be set, but a field with such a name can.
class N { static name = "own"; } N.name = "set"; class M {} const said = []; for (const f of [() => { M.prototype = {}; }, () => { M.name = "x"; }, () => { M.length = 3; }]) { try { f(); said.push("no error"); } catch (e) { said.push(e.name); } }
console.log(N.name, M.name, M.length, said.join());
