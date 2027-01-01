var wrap = (cb, mod) => () => (mod || cb((mod = { exports: {} }).exports, mod), mod.exports);
var req_a = wrap(function(exports, module) { class A { constructor(b) { this.builder = b } root(x) { this.builder("A" + x) } } module.exports = A; });
var req_b = wrap(function(exports, module) {
  var A = req_a();
  class B extends A { esc(f) { const own = this.builder; let s = ""; try { this.builder = (x) => { s += x }; f() } finally { this.builder = own } own(s + "!") }
    root(x) { if (x.parent && x.parent.type === "document") this.esc(() => this.root(1)); else this.esc(() => super.root(x.v)) } }
  module.exports = function (n, b) { new B(b).root(n) };
});
var A = req_a(); let kinds = [A]; let out = ""; const str = req_b(); for (const x of JSON.parse('[{"v":1},{"v":2},{"v":3}]')) str(x, (i) => { out += i }); console.log(out, kinds[0] === A, new A((x) => {}).root.length);
