// Lists that can have anything in them, and then a hole, compiled: who reads it gets undefined, also if the interpreter made the hole.
const any = (x) => x;
const what = (x) => (x === undefined) + ' ' + typeof x + ' ' + (x == null) + ' ' + (x ?? 'none');
const by = {
  of: (l) => { let s = ''; for (const x of l) s += what(x) + ';'; return s; },
  at: (l) => { let s = ''; for (let i = 0; i < l.length; i++) s += what(l[i]) + ' ' + (i in l) + ';'; return s; },
  each: (l) => { let s = ''; l.forEach((x, i) => { s += i + what(x) + ';'; }); return s; },
  map: (l) => l.map(what).length + l.map((x) => '' + x).join(),
  spread: (l) => [...l].map(what).join(),
  parts: (l) => { const [a, b, c = 'usual', d, ...rest] = l; return [a, b, c, d].map(what).join() + rest.length; },
  find: (l) => l.findIndex((x) => x === undefined) + ' ' + l.indexOf(undefined) + ' ' + l.includes(undefined),
  ends: (l) => { const c = l.slice(); return what(c.pop()) + what(c.shift()) + what(c.at(1)) + c.length; },
  sums: (l) => l.reduce((s, x) => s + typeof x, ''),
  joined: (l) => l.join('-') + String(l) + JSON.stringify(l.map((x) => typeof x === 'bigint' ? 1 : x)),
  sorted: (l) => l.slice().sort((a, b) => ('' + a < '' + b ? -1 : 1)).map(what).join(),
};
const show = (name, l) => { for (const k in by) { let s; try { s = by[k](l); } catch (e) { s = e.name; } console.log(name, k, s); } };
const makers = {
  beyond: () => { const l = [0.5, 1.5]; l[3] = 5n; return l; },
  texts: () => { const l = ['a', 'b']; l[4] = null; return l; },
  mixed: () => { const l = [any(1), 'x', null, true, 2n]; l[7] = 'far'; return l; },
  longer: () => { const l = [any(1), 'x', null, 3n]; l.length = 6; return l; },
  gone: () => { const l = [any(1), 'x', null, 3n, true]; delete l[1]; return l; },
  written: () => [any(1), , 'x', 3n],
  room: () => { const l = new Array(5); l[1] = 'x'; l[2] = 4n; l[4] = null; return l; },
  handed: () => { const l = [any(1), 'x']; for (let i = 0; i < 3; i++) l[l.length + (i === 1)] = i === 1 ? 7n : 'k' + i; return l; },
  parsed: () => { const l = JSON.parse('[1,"x",null,true,{"a":1}]'); l[6] = 9n; return l; },
  joined: () => [1, 'x'].concat([, null], [3n]),
  large: () => { const l = []; for (let i = 0; i < 40; i++) l.push(i % 3 ? 'k' + i : i % 2 ? null : BigInt(i)); delete l[33]; return l; },
};
for (const k in makers) { show(k, makers[k]()); const l = makers[k](); l.push('end'); l[l.length + 2] = 1; console.log(by.at(l)); }
// As a property, in an object, and in a list of such lists.
class Box { constructor(l) { this.l = l; this.first = l[1]; } }
const boxes = Object.keys(makers).map((k) => new Box(makers[k]())); console.log(boxes.map((b) => what(b.first) + b.l.length).join());
for (const b of boxes) for (const x of b.l) if (x === undefined) b.first = 'hole'; console.log(boxes.map((b) => typeof b.first).join());
