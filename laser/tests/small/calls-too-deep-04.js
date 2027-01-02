// Each way to call, until it goes too deep. It has to be a RangeError that can be caught, and all goes on afterwards.
function trap(name, f) {
  let r;
  try { r = f(); r = 'came back with ' + typeof r; } catch (e) { r = e instanceof RangeError ? 'RangeError' : e && e.name; }
  console.log(name, r);
}
const again = (n) => { let s = 0; for (let i = 0; i < 100; i++) s += i; return s; };
trap('bound', () => { let g; function f() { return g() + 1; } g = f.bind(1, 2, 3); return g(); });
trap('construct', function f() { return Reflect.construct(function () { f(); }, []); });
trap('replace all', function f() { return 'aa'.replace(/a/g, f); });
trap('after all of that', () => again(1));
let most = 0;
(function down(n) { most = n; if (n < 3000) down(n + 1); })(0);
console.log(most);
