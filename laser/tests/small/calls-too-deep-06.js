// Each way to call, until it goes too deep. It has to be a RangeError that can be caught, and all goes on afterwards.
function trap(name, f) {
  let r;
  try { r = f(); r = 'came back with ' + typeof r; } catch (e) { r = e instanceof RangeError ? 'RangeError' : e && e.name; }
  console.log(name, r);
}
const again = (n) => { let s = 0; for (let i = 0; i < 100; i++) s += i; return s; };
trap('call', function f() { return f.call(1) + 1; });
trap('bound a lot', () => { let g = (...a) => a.length; for (let i = 0; i < 1000; i++) g = g.bind(null, i); return g() === 1000 ? 'ok' : g(); });
trap('extends', () => { let C = class { }; for (let i = 0; i < 200; i++) C = class extends C { }; return typeof new C(); });
trap('after all of that', () => again(1));
let most = 0;
(function down(n) { most = n; if (n < 3000) down(n + 1); })(0);
console.log(most);
