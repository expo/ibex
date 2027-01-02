// Every kind of function, called in every way. The log has `this`, the arguments, new.target, the result, and what was thrown.
const log = [];
const out = (...a) => log.push(a.join(' '));
class Weird extends Array {}
function list(x, d) { let s = ''; for (let i = 0; i < x.length; i++) s += (i ? ',' : '') + show(x[i], d); return s; }
function show(x, d = 0) {
  if (x === undefined) return 'undefined';
  if (x === null) return 'null';
  if (x === globalThis) return 'global';
  if (typeof x === 'string') return JSON.stringify(x);
  if (typeof x === 'symbol') return x.toString();
  if (typeof x === 'function') return 'fn:' + names.get(x);
  if (typeof x !== 'object') return typeof x + ':' + String(x);
  if (x instanceof Error) return x.name + '(' + (x instanceof RangeError ? x.message : '') + ')';
  if (d > 2) return '…';
  if (Array.isArray(x)) return '[' + (x.length > 8 ? x.length + ' of ' + show(x[0], d + 1) + '..' + show(x[x.length - 1], d + 1) : list(x, d + 1)) + ']';
  const p = Object.getPrototypeOf(x), c = p && Object.getOwnPropertyDescriptor(p, 'constructor');
  return (c && typeof c.value === 'function' ? c.value.name : p ? 'odd' : 'bare') + '{' + Object.keys(x).map((k) => { const g = Object.getOwnPropertyDescriptor(x, k); return k + ':' + (g.get ? 'get' : show(g.value, d + 1)); }).join(',') + '}';
}
const names = new Map();
const seen = (kind, self, args, nt) => { out('   in', kind, 'this=' + show(self), 'args=' + show([...args]), 'nt=' + (nt === undefined ? 'undefined' : typeof nt === 'function' ? nt.name || 'anonymous' : show(nt))); return kind + args.length; };
const outer = { outer: 1 };
const kinds = {};
function add(name, f) { kinds[name] = f; names.set(f, name); }
add('plain', function (a, b) { return seen('plain', this, arguments, new.target); });
const arrowOf = { outer: 1, make() { return (...a) => { out('   in arrow this=' + show(this.outer), show(a)); return a.length; }; } };
add('arrow', arrowOf.make());
add('class', class Klass { constructor(a, b) { this.a = a; seen('class', this, arguments, new.target); } });
add('fields', class Fields { x = 1; #p = 2; constructor(a) { this.y = this.#p + (a | 0); } });
add('extArray', class ExtArray extends Array { constructor(...a) { super(...a); this.k = 1; } });
add('extMap', class ExtMap extends Map {});
add('extError', class ExtError extends Error { constructor(m) { super(m); } });
add('extNull', class ExtNull extends null { static s() { return 1; } });
add('extNull2', class ExtNull2 extends null { constructor() { return Object.create(new.target.prototype); } });
add('extPlain', class ExtPlain extends kinds.plain { constructor(a) { super(a, 7); this.z = a; } });
add('returnsObj', class ReturnsObj extends kinds.class { constructor(a) { super(a); return { other: a }; } });
add('returnsPrim', class ReturnsPrim extends kinds.class { constructor(a) { super(a); return 1; } });
add('noSuper', class NoSuper extends kinds.class { constructor(a) { out('   noSuper'); } });
add('generator', function* gen(a, b) { const r = yield seen('generator', this, arguments, new.target); yield r; return a; });
class Other { static tag = 1; }
Object.defineProperty(Other, 'name', { value: 'Other' });
const many = Array.from({ length: 300 }, (_, i) => i);
const argsets = [[], [1], [1, 'two'], [1, 'two', null, {}], many];
const ways = {};
const once = {
  template: (f) => f`a${1}b${2}c`,
  map: (f) => ['p', 'q'].map(f, outer),
  forEach: (f) => ['p'].forEach(f),
  sort: (f) => [3, 1, 2].sort(f),
  from: (f) => Array.from([7, 8], f, outer),
  replace: (f) => 'abcb'.replace(/b/g, f),
  replaceAll: (f) => 'abcb'.replaceAll('b', f),
  toString: (f) => `${{ toString: f, valueOf() { return 'v'; } }}`,
  valueOf: (f) => 1 + { valueOf: f, toString() { return 's'; } },
  toPrimitive: (f) => +{ [Symbol.toPrimitive]: f },
  toJSON: (f) => JSON.stringify({ a: { toJSON: f } }),
};
const kindNames = Object.keys(kinds).slice(4);
function attempt(way, w, kind, a) {
  const f = kinds[kind];
  let r;
  try {
    const x = a ? w(f, a) : w(f);
    r = 'gives ' + show(x);
    if (x && typeof x === 'object' && typeof x.next === 'function' && Object.prototype.toString.call(x) === '[object Generator]') {
      r += ' ' + show(x.next(1)) + show(x.next('sent')) + show(x.next()) + show(x.next());
    }
    if (x && typeof x === 'object' && x instanceof Promise) x.then((y) => later.push(way + ' ' + kind + ' later ' + show(y)), (y) => later.push(way + ' ' + kind + ' rejects ' + show(y)));
  } catch (e) { r = 'throws ' + (e instanceof Error ? e.name : show(e)); }
  out(way, kind, a ? a.length : '-', r);
}
const later = [];
for (const kind of kindNames) {
  for (const way in ways) for (const a of argsets) attempt(way, ways[way], kind, a);
  for (const way in once) attempt(way, once[way], kind);
}
// a print with all of it is long: a sum of each part, and the parts themselves, a kind at a time
let h = 0;
for (const l of log) { for (let i = 0; i < l.length; i++) h = (h * 31 + l.charCodeAt(i)) | 0; }
console.log(log.length, h);
for (let i = 0; i < log.length; i += 100) console.log(log.slice(i, i + 100).join('\n'));
setTimeout(() => console.log(later.join('\n')), 0);
