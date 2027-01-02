// Private fields of objects that nothing is known about.
class A { #x; #n = 1; #o = { v: 1 }; static #count = 0; constructor(x) { this.#x = x; A.#count++; } static read(o) { return o.#x; } static write(o, v) { o.#x = v; return o.#x; } static has(o) { return #x in o; } add(o) { this.#n += o.#n; return this.#n; } deep(o) { return o.#o.v++; } static get count() { return A.#count; } #m() { return "m" + this.#x; } get #g() { return this.#n; } set #g(v) { this.#n = v; } static call(o) { return o.#m() + o.#g + (o.#g = 5) + o.#g; } static bad(o) { o.#m = 1; } }
class B extends A { #x = "b"; other = 1; both(o) { return this.#x + o.#x + A.read(o); } }
const id = (x) => x, S = Symbol("s"), any = [new A(1), new B(undefined), new A("t"), new B({ q: 1 }), new A(null), new A(2.5), new A(true), new A(10n), new B(S)].map(id);
const show = (v) => typeof v === "symbol" ? "sym" : typeof v === "bigint" ? v + "n" : JSON.stringify(v) ?? "undefined";
const tried = (f) => { try { return show(f()); } catch (e) { return e.constructor.name; } };
let sum = 0;
for (let r = 0; r < 80; r++) {
  const l = any.map((o, i) => [tried(() => A.read(o)), tried(() => A.write(o, r % 3 ? r + i : any[(i + r) % 9] === o ? "self" : r % 2 ? { r } : S)), any[0].add(o) > 0, any[1].deep(o), A.has(o)].join());
  sum += l.join("").length; if (r % 40 === 39) console.log(l.join(" "));
}
console.log(sum, A.count, any[1].both(any[3]), any.map((o) => A.call(o)).join(" ").replace(/[\d]{4,}/g, "#"));
for (const o of [{}, null, undefined, 5, "t", [], () => 1, new Proxy(any[0], {}), Object.create(any[0]), JSON.parse('{"x":1}')]) console.log(tried(() => A.read(o)), tried(() => A.write(o, 1)), tried(() => A.has(o)), tried(() => A.call(o)), tried(() => A.bad(any[0])));
Object.freeze(any[0]); console.log(tried(() => A.write(any[0], "frozen")), tried(() => A.read(any[0])));
class Ret { constructor(o) { return o; } } class Put extends Ret { #p = 1; static get(o) { return o.#p; } static set(o, v) { return o.#p = v; } }
const plain = { a: 1 }, arr = [1], fn = () => 2; for (const o of [plain, arr, fn]) { console.log(tried(() => Put.get(o))); new Put(o); console.log(Put.get(o), Put.set(o, "new"), Put.get(o), Object.keys(o).join(), tried(() => new Put(o))); }
