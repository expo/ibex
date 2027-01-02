// Each way to call, until it goes too deep. It has to be a RangeError that can be caught, and all goes on afterwards.
function trap(name, f) {
  let r;
  try { r = f(); r = 'came back with ' + typeof r; } catch (e) { r = e instanceof RangeError ? 'RangeError' : e && e.name; }
  console.log(name, r);
}
const again = (n) => { let s = 0; for (let i = 0; i < 100; i++) s += i; return s; };
trap('toJSON', () => { const o = { toJSON() { return JSON.stringify(this); } }; return JSON.stringify(o); });
trap('proxy get', () => { const p = new Proxy({}, { get(t, k, r) { return r[k]; } }); return p.x; });
trap('async generator', () => { async function* f() { yield* f(); } f().next().then((x) => console.log('?', x), (e) => console.log('async generator rejects', e.name)); });
trap('after all of that', () => again(1));
let most = 0;
(function down(n) { most = n; if (n < 3000) down(n + 1); })(0);
console.log(most);
