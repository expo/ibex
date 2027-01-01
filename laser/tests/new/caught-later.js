// What a variable holds in `catch` when something came up before the compiler knew more about it.
const parse = JSON.parse, l = [1, 2, 3, 4, 5, 6].map(i => ({ a: i, b: i + 1, e: i + 4 }));
const f = x => { if (x % 2) throw new Error('no ' + x); return x * 2; };
function used(l, f) { const out = []; for (const o of l) { try { out.push(f(o.b), o.e); } catch (e) { out.push(e.message, o.a); } } return out; }
function after(l, f) { const out = []; for (const o of l) { try { f(o.b); out.push(o.e); } catch (e) { out.push(o.a); } } return out; }
function first(l, f) { let s = ''; for (const o of l) { try { s += f(o.b + 1) + o.e; } catch (e) { s += 'c' + o.a; } } return s; }
console.log(used(l, f).join(), after(l, f).join(), first(l, f));
function none(o) { try { const x = o.b; return x + o.c; } catch (e) { return o === null ? 'null' : o === undefined ? 'undefined' : typeof o; } }
console.log([null, undefined, { b: 1, c: 2 }, 5, null].map(none).join());
function set(n, f) { const out = []; let x = -1, y = 'y'; for (let i = 0; i < n; i++) { try { x = i; f(i); y = 'y' + i; f(i + 1); x = 'done'; f(i >> 1); } catch (e) { out.push(x, y); } } return out.join(); }
console.log(set(9, f));
function made(n, f) { const out = []; for (let i = 0; i < n; i++) { let o; try { o = f(i); o = { v: o, w: f(i + 2) }; f(i / 2 | 0); o.v++; f(o.v); } catch (e) { out.push(typeof o, o && o.v); } finally { out.push(i); } } return out.join(); }
console.log(made(8, f));
function nested(l, f) { const out = []; for (const o of l) { try { try { f(o.b); out.push('in' + o.e); } catch (e) { out.push('c' + o.a); f(o.a + 1); f(o.a); out.push(o.e); } finally { out.push('f' + o.b); } } catch (e) { out.push('outer' + o.a + e.message); } } return out.join(); }
console.log(nested(l, f));
function kinds(l) { const out = []; for (const o of l) { try { const t = o.name.length; out.push(t + o.size.w); } catch (e) { out.push(o === null ? 'none' : Object.keys(o).join('+')); } } return out.join(); }
console.log(kinds([{ name: 'abc', size: { w: 1 } }, null, { name: 'x' }, { size: 3 }, parse('{"name":"parsed","size":{"w":5}}'), parse('{"name":"q","size":null}'), null]));
async function later(l, f) { const out = []; for (const o of l) { try { out.push(await f(o.b), o.e); } catch (e) { out.push(e.message, o.a); } } return out.join(); }
later(l, async x => f(x)).then(x => console.log(x)); later(l, f).then(x => console.log(x));
function* gen(l, f) { for (const o of l) { try { yield f(o.b); yield o.e; } catch (e) { yield 'c' + o.a; } } }
console.log([...gen(l, f)].join());
