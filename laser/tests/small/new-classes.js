// A class that is made twice is two classes, each with its own static properties.
const mk = () => class { static n = 0; static up() { return ++this.n } };
const A = mk(), B = mk(); A.up(); A.up(); console.log(A.n, B.n, A === B, new A() instanceof B);
