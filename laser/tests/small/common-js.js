// Modules as bundlers write them: each runs once, some need each other, one is asked for again after it failed.
var __commonJS = (cb, mod) => () => (mod || cb((mod = { exports: {} }).exports, mod), mod.exports);
var log = [];
var require_base = __commonJS(function(exports, module) {
  let count = 0; const made = [];
  class Base { constructor(n) { this.n = n; made.push(count++) } name() { return "base" + this.n } static make(n) { return new this(n) } }
  function total() { return count + "/" + made.length }
  Base.total = total; module.exports = Base; log.push("base");
});
var require_derived = __commonJS((exports, module) => {
  var Base = require_base(); let late = () => later; log.push("derived");
  class Derived extends Base { constructor(n) { super(n * 2); this.kids = [] } name() { return "<" + super.name() + ">" } all() { return this.kids.map((k) => super.name() + k.name()).join() } }
  exports.Derived = Derived; exports.early = (() => { try { return late() } catch (e) { return e.name } })(); let later = 5; exports.late = late; var twice = typeof hoisted; var hoisted = 1; exports.twice = twice;
});
var require_a = __commonJS(function(exports) { exports.first = 1; var b = require_b(); exports.sum = () => b.value + exports.first; });
var require_b = __commonJS(function(exports) { var a = require_a(); exports.seen = Object.keys(a).join(); exports.value = 10; exports.a = a; });
var require_bad = __commonJS(function(exports, module) { exports.x = 1; class Bad { m() { return 2 } } exports.Bad = Bad; if (log.length) throw new Error("bad"); exports.y = 2; });
var { Derived, early, late, twice } = require_derived(), Base = require_base();
let s = "";
for (const n of JSON.parse("[1,2,3,4]")) { const d = Derived.make(n); d.kids.push(new Base(n), new Derived(n)); s += d.name() + d.all() + (d instanceof Base) + ";" }
console.log(s, Base.total(), early, late(), twice, log.join());
console.log(require_a().sum(), require_b().seen, require_b().a === require_a());
for (let i = 0; i < 2; i++) try { const m = require_bad(); console.log(Object.keys(m).join(), new m.Bad().m()) } catch (e) { console.log(e.message) }
