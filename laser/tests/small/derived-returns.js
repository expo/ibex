// A derived constructor that returns something.
class B { constructor() {} } class D extends B { constructor(x) { super(); return x } }
try { new D(""); console.log("no") } catch (e) { console.log(e.name, e.message) } console.log(new D(undefined) instanceof D);
