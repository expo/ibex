// Private names on the object that the constructor of a parent gave.
class A { constructor(arg) { return arg } } class C extends A { #x; constructor(arg) { super(arg) } static has(o) { return #x in o } }
var c = new C(); console.log(C.has(c), C.has({})); try { new C(c); console.log("nothing") } catch (e) { console.log(e.name) } const o = {}; new C(o); console.log(C.has(o));
