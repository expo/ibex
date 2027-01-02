// Reads and writes of elements, in functions that take anything, of arrays that are stored in all the ways there are.
const make = {
  ints: () => [1, 2, 3, 4, 5],
  bytes: () => { const l = []; for (let i = 0; i < 6; i++) l.push(i * 40 & 255); return l; },
  halves: () => [0.5, 1.5, 2.5, -0, NaN],
  bools: () => [true, false, true, true, false],
  texts: () => ['a', 'bc', '', 'def', 'g'],
  same: () => [7, 7, 7, 7, 7],
  nothing: () => [undefined, undefined, undefined, undefined],
  nulls: () => [null, null, null, null],
  objects: () => [{ a: 1 }, { a: 2 }, { a: 3 }, { a: 4 }],
  lists: () => [[1], [2, 3], [], [4]],
  mixed: () => [1, 'x', null, undefined, { a: 1 }, true, 2.5],
  pair: () => ['k', 5],
  empty: () => [],
  gaps: () => [1, , 3, , 5],
  long: () => new Array(5),
  filled: () => new Array(5).fill(0),
  extra: () => { const l = [1, 2, 3, 4]; l.name = 'x'; return l; },
  frozen: () => Object.freeze([1, 2, 3, 4]),
  spare: () => { const l = [1, 2, 3, 4, 5, 6]; l.length = 3; return l; },
  i8: () => new Int8Array([1, -2, 3, -4]), u8: () => new Uint8Array([1, 2, 3, 255]), u16: () => new Uint16Array([1, 2, 65535]), i32: () => new Int32Array([1, -2, 3]),
  u32: () => new Uint32Array([1, 2, 4294967295]), f32: () => new Float32Array([0.5, 1.5]), f64: () => new Float64Array([0.1, 0.2, NaN]), b64: () => new BigInt64Array([1n, -2n]),
};
const show = (x) => typeof x === 'bigint' ? x + 'n' : Object.is(x, -0) ? '-0' : x !== null && typeof x === 'object' ? JSON.stringify(x) : String(x);
const all = (l) => { const r = []; for (let i = 0; i < l.length; i++) r.push(i in l ? show(l[i]) : '_'); return `${l.length}:${r.join()}`; };
function read(l, i) { return l[i]; }
function write(l, i, x) { l[i] = x; }
function take(l, i) { return delete l[i]; }
function swap(l, i, j) { const x = l[i]; l[i] = l[j]; l[j] = x; }
function sum(l) { let s = 0; for (let i = 0; i < l.length; i++) s += Number(l[i]) || 0; return s; }
const at = [0, 1, 2, 3, 4, 5, 6, 100, -1, 0.5, -0, NaN, '1', '01', 'length', 4294967295];
const put = [9, -9, 1e10, 0.25, 'text', null, undefined, true, { a: 5 }, [1], -0, NaN];
const attempt = (f) => { try { return show(f()); } catch (e) { return e.constructor.name; } };
const lines = [];
for (let round = 0; round < 3; round++) for (const name in make) {
  const out = [];
  for (const i of at) out.push(attempt(() => read(make[name](), i)));
  lines.push(`${name} read ${out.join()}`);
  if (!name.startsWith('b6')) {
    const w = [];
    for (const i of [0, 1, 3, 4, 5, 7]) for (const x of put) { const l = make[name](); w.push(attempt(() => { write(l, i, x); return all(l); })); }
    lines.push(`${name} write ${w.join(' ')}`);
  }
  const t = [];
  for (const i of [0, 2, 3, 9]) { const l = make[name](); t.push(attempt(() => { const r = take(l, i); const before = all(l), y = show(read(l, i)); write(l, i, l[0]); swap(l, 0, i); return `${r} ${before} ${y} ${all(l)} ${sum(l)}`; })); }
  lines.push(`${name} take ${t.join(' ')}`);
}
let h = 0;
for (const l of lines) for (let i = 0; i < l.length; i++) h = (h * 31 + l.charCodeAt(i)) | 0;
console.log(lines.slice(0, lines.length / 3).join('\n'));
console.log(h);
