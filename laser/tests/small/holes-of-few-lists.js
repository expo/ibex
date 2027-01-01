// A list that can have anything in it gets a hole from the interpreter, and compiled code reads it. Few lists for each function, so that the compiler knows them. It once gave out the hole itself:
// `x === undefined` said false, and typeof 'boolean'.
{
  const what = (x) => (x === undefined) + ' ' + typeof x + ' ' + (x == null) + ' ' + (x ?? 'none') + '; ', all = (l) => { let s = ''; for (const x of l) s += what(x); return s; };
  const a = [0.5, 1.5]; a[3] = 5n; console.log(all(a)); const b = ['a', 'b']; b[3] = 5n; console.log(all(b)); console.log(all([true, 5n, {}]));
}
{
  const all = (l) => { let s = ''; for (let i = 0; i < l.length; i++) s += '' + l[i]; return s; };
  const a = [0.5, 1.5]; a[3] = 5n; console.log(all(a)); const b = ['a', 'b']; b[3] = 5n; console.log(all(b), all([true, 5n, 's'])); console.log(a.map((x) => '' + x).join(), a.concat([1]).map(String).join());
}
{ const count = (l) => { let n = 0; for (let i = 0; i < l.length; i++) if (l[i] === undefined) n++; return n; }; const a = [0.5, 1.5]; a[3] = 5n; console.log(count(a)); }
{ const l = [1, 'x']; l[5] = 5n; const [a, b, c = 'usual', d] = l; console.log(a, b, c, d, l.length, [...l].map((x) => typeof x).join()); }
{ const l = [1, 'x', 5n]; l.length = 5; let s = ''; for (const x of l) s += typeof x; console.log(s, l.pop() === undefined, l.at(-1) === undefined, l.indexOf(undefined), l.includes(undefined)); }
{ const l = [1, 'x', 5n, null]; delete l[1]; let s = ''; l.forEach((x) => { s += typeof x; }); for (const x of l) s += ' ' + (x === undefined); console.log(s); }
{ class A { constructor() { this.l = [1, 'x', 5n]; } far(i, x) { this.l[i] = x; return this; } none() { return this.l.filter((x) => x === undefined).length + ' ' + this.l.findIndex((x) => x === undefined); } } console.log(new A().far(6, null).none()); }
{ const l = JSON.parse('[1,"x",null]'); l[5] = 5n; let s = ''; for (const x of l) s += x === undefined ? 'u' : x === null ? 'n' : 'x'; console.log(s); }
