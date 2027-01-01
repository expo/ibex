// A getter that `bind` made takes itself away in the middle, and what it is bound to is built in and still needs `this`, the function or the arguments: nobody else has them.
const junk = [];
function churn(n = 60) { let last; for (let i = 0; i < n; i++) { last = { i, s: 'x' + i, a: [i, i + 1] }; junk[i & 63] = last; } return last; }
const gone = (o) => { delete o.g; churn(); };
const put = (o, get) => { Object.defineProperty(o, 'g', { configurable: true, enumerable: true, get }); churn(8); return o; };
const ways = {
  text: (o, k) => Error.prototype.toString.bind({ name: { toString() { gone(o); return 'name' + k; } }, message: 'm'.repeat(k + 20) + k }),
  apply: (o, k) => { const own = { tag: 'own' + k }; return Function.prototype.apply.bind(function (a, b) { churn(); return own.tag + a + b + this.w; }, { w: 'w' + k }, { get length() { gone(o); return 2; }, get 0() { churn(); return 'A' + k; }, get 1() { churn(); return 'B' + k; } }); },
  sorted: (o, k) => Array.prototype.sort.bind({ length: 3, 0: 'c' + k, 1: { toString() { gone(o); return 'b' + k; } }, 2: 'a' + k }, (a, b) => { churn(8); return `${a}` < `${b}` ? -1 : 1; }),
  joined: (o, k) => Array.prototype.join.bind([{ toString() { gone(o); return 'first' + k; } }, 'second' + k, { toString: () => 'third' + k }], '<' + k + '>'),
  made: (o, k) => Reflect.construct.bind(null, function () { gone(o); this.v = 'v' + k; churn(); }, [], class { get w() { return this.v; } }),
};
const pad = () => { const a = []; for (let i = 0; i < 20; i++) a.push({ p: i, q: i + 1, r: i + 2, s: i + 3 }); return a.length; };
const setup = (o, way, k, more) => { pad(); let f = way(o, k); pad(); for (let i = 0; i < more; i++) { f = f.bind({ i }, 'arg' + i); pad(); } put(o, f); };
const show = (x) => typeof x === 'string' ? x : x.w ?? [x[0], x[1], x[2]].join();
for (const [name, way] of Object.entries(ways)) for (const more of [0, 1, 3]) {
  const s = []; for (let k = 0; k < 4; k++) { const o = {}; setup(o, way, k, more); s.push(k & 1 ? show(o.g) : show(Object.values(o)[0])); s.push('g' in o); }
  console.log(name, more, s.join(' '));
}
