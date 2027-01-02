// Private methods that are generators or asynchronous.
var C = class { #m() { return 42 } * #g() { yield 1; yield 2 } get gen() { return this.#g } method() { return this.#m() } own() { return [...this.#g()].join() } async #a() { return 7 } go() { return this.#a() } };
var c = new C(); console.log(c.method(), c.own(), typeof c.gen, [...c.gen()].join()); c.go().then((x) => console.log(x)); const o = Object.getOwnPropertyDescriptor(C.prototype, "method"); console.log(typeof o.value, c.method(), new C().own());
