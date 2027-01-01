// Each way to call, until it goes too deep. It has to be a RangeError that can be caught, and all goes on afterwards.
function trap(name, f) {
  let r;
  try { r = f(); r = 'came back with ' + typeof r; } catch (e) { r = e instanceof RangeError ? 'RangeError' : e && e.name; }
  console.log(name, r);
}
const again = (n) => { let s = 0; for (let i = 0; i < 100; i++) s += i; return s; };
trap('async', () => { let deep = 0; async function f() { deep++; await f(); } f().catch((e) => console.log('async rejects', e.name, deep > 100)); });
trap('caught inside', () => { let n = 0; function f() { n++; try { f(); } finally { n--; } } try { f(); } catch (e) { if (!(e instanceof RangeError)) throw e; } return n === 0 ? 1 : 'wrong'; });
trap('method', () => { const o = { m() { return this.m() + 1; } }; return o.m(); });
trap('after all of that', () => again(1));
let most = 0;
(function down(n) { most = n; if (n < 3000) down(n + 1); })(0);
console.log(most);
