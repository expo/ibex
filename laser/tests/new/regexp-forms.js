// Regular expressions that are made once, made each time, exchanged, changed, or given properties, at the places that use them.
function suite() {
  const a = /^b(a)/, b = /b(a)/g, c = /x+/gi; let d = /q/;
  const run = (s, n) => { let t = 0; for (let i = 0; i < n; i++) { if (a.exec(s)) t += a.exec(s)[1].length; if (b.exec(s)) t += b.lastIndex; t += s.replace(c, 'yy').length; if (d.test(s)) t += 100; } return t; };
  return { a, b, c, run, set: (x) => { d = x; } };
}
const s = suite(), s2 = suite(); console.log(s.run('ba xXx q ba', 20), s.b.lastIndex, s2.run('no', 3));
s.set(/b/); console.log(s.run('ba', 4)); s.set(/^z/y); console.log(s.run('zba', 5)); s.set({ test: () => true }); console.log(s.run('ba', 2));
s.a.exec = function (x) { return x === 'ba' ? ['', 'own!'] : null; }; console.log(s.run('ba', 3), s2.run('ba', 3)); delete s.a.exec; console.log(s.run('ba', 3));
const fresh = (x, k) => { const r = /(\d+)-(\w)/; if (k) r.exec = () => null; const m = r.exec(x); return m ? m[1] + m[2] + m.index : 'none'; }; for (const x of ['12-a', 'zz 7-b', 'q']) console.log(fresh(x, false), fresh(x, true));
const either = (r, x) => r.exec(x); const p = /a(b)?/, q = /a(c)?/g; for (const x of ['ab', 'ac', 'xx']) console.log(JSON.stringify(either(p, x)), JSON.stringify(either(q, x)), q.lastIndex, JSON.stringify(either(new RegExp('a(b)?'), x)), JSON.stringify(either(new RegExp('(a)', 'g'), x)));
const loop = (x) => { const g = /[aeiou]/g; let m, l = []; while ((m = g.exec(x))) l.push(m[0] + m.index); return l.join(); }; console.log(loop('education'), loop('xyz'), loop('aa'));
const old = RegExp.prototype.exec; let calls = 0; RegExp.prototype.exec = function (x) { calls++; return old.call(this, x); }; console.log(s2.run('ba x', 2), fresh('9-z', false), calls > 0); RegExp.prototype.exec = old; console.log(s2.run('ba x', 2), loop('oui'));
