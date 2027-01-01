// The constructor of a parent that gives a Proxy.
let arr = []; class ProxyBase { constructor() { return new Proxy(this, { get: function (obj, prop) { arr.push(prop); return obj[prop] } }) } }
class Test extends ProxyBase { #f = 3; method() { return this.#f } }
let t = new Test(); let r = t.method(); console.log(r, arr.length, arr);
