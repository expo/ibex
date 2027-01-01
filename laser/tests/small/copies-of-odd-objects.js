// Copies of objects whose properties are fixed, hidden, private, or named by numbers and symbols: `{ ...x }`, `{ a: 1, ...x }`, `{ a, ...rest } = x`, Object.assign, compiled.
const sym = Symbol('s');
class Base { #secret = 42; constructor(o) { this.a = 1; if (o) return o; } static has(x) { return #secret in x; } }
class Sub extends Base { constructor(o) { super(o); this.b = 2; } }
const odd = () => Object.defineProperties({ a: 1, [sym]: 's' }, { ro: { value: 9, enumerable: true }, hid: { value: 8, configurable: true }, fix: { value: 7, writable: true, enumerable: true } });
const frozen = () => Object.freeze({ a: 1, b: 'b' });
const told = (x) => Reflect.ownKeys(x).map((k) => { const d = Object.getOwnPropertyDescriptor(x, k); return String(k) + '=' + d.value + (d.writable ? 'w' : '') + (d.enumerable ? 'e' : '') + (d.configurable ? 'c' : ''); }).join() + ' ' + Base.has(x) + ' ' + Object.isFrozen(x);
const one = (x) => ({ ...x }), front = (x) => ({ ...x, z: 9 }), behind = (x) => ({ a: 0, ...x }), two = (x, y) => ({ ...x, ...y }), over = (x) => ({ ...x, a: 'new', ro: 'new' });
const rest = ({ a, ...r }) => r, given = (x) => Object.assign({}, x), given2 = (x) => Object.assign({ ro: 0 }, x);
for (let i = 0; i < 3; i++) {
  for (const x of [odd(), frozen(), new Sub(new Base()), new Sub(), { 1: 'one', b: 2 }]) {
    console.log(told(one(x))); console.log(told(front(x))); console.log(told(behind(x))); console.log(told(two(x, odd()))); console.log(told(two({ q: 1 }, x)));
    console.log(told(over(x))); console.log(told(rest(x))); console.log(told(given(x))); console.log(told(given2(x)));
    const c = behind(x); c.ro = 'changed'; c.fix = 'changed'; c.a = 5; console.log(told(c));
  }
}
// Few kinds of objects for each function, so that the compiler knows them.
{ const src = odd(), copy = (o) => ({ ...o }); const c = copy(src); c.ro = 'x'; c.fix = 'y'; console.log(told(c)); }
{ const src = odd(), copy = (o) => ({ first: 1, ...o }); const c = copy(src); c.ro = 'x'; c.fix = 'y'; console.log(told(c)); }
{ const src = frozen(), copy = ({ a, ...r }) => r; const c = copy(src); c.b = 'x'; console.log(told(c)); }
{ const s = new Sub(new Base()), copy = (o) => ({ ...o }); console.log(told(copy(s)), Base.has(s)); }
{ const s = new Sub(new Base()), copy = (o) => ({ ...o, z: 1 }); console.log(told(copy(s)), Base.has(s)); }
{ const s = new Sub(new Base()), copy = ({ b, ...r }) => r; console.log(told(copy(s)), Base.has(s)); }
