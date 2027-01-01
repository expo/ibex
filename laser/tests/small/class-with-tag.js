// Classes that name themselves with Symbol.toStringTag.
class Token { constructor(kind, n) { this.kind = kind; this.n = n } get [Symbol.toStringTag]() { return "Token" } toJSON() { return { kind: this.kind } } }
class Base { constructor(x) { this.x = x } get [Symbol.toStringTag]() { return "Tag" + this.x } }
class Sub extends Base { constructor(x, y) { super(x); this.y = y } }
class Fixed { static get [Symbol.toStringTag]() { return "F" } [Symbol.toStringTag] = "own" }
class Plain { constructor() { this.a = 1 } }
let sum = 0; const list = [];
for (let i = 0; i < 50; i++) { const t = new Token("k" + i % 3, i); sum += t.n; list.push(t) }
console.log(sum, list.length, `${list[1]}`, String(list[2]), "" + list[3], JSON.stringify(list.slice(0, 3)));
const s = new Sub(4, 5), t = list[0];
console.log(`${s}`, s.x + s.y, s[Symbol.toStringTag], Object.prototype.toString.call(s), Object.prototype.toString.call(t), t[Symbol.toStringTag]);
console.log(t, s, new Plain(), new Fixed(), `${new Fixed()}`, Object.prototype.toString.call(Fixed));
console.log(Object.keys(t), Symbol.toStringTag in t, Object.hasOwn(t, Symbol.toStringTag), t instanceof Token);
const d = Object.getOwnPropertyDescriptor(Token.prototype, Symbol.toStringTag);
console.log(typeof d.get, d.get.name, d.set, d.enumerable, d.configurable, Reflect.ownKeys(Token.prototype));
const inspect = (v) => typeof v === "object" && v !== null ? `[${v[Symbol.toStringTag] ?? v.constructor.name}]` : String(v);
console.log(inspect(t), inspect(s), inspect(new Plain()), inspect([]), inspect(3));
