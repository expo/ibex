// `await` at the top of a program, on values that nobody else has, and `arguments` handed to something that is no `apply`.
const junk = (n) => { let s = 0; for (let i = 0; i < n; i++) { const o = { a: [i, i + 1], t: "junk " + i }; s += o.a[1] + o.t.length; } return s; };
let k = 0; const fresh = () => ({ mark: ++k, l: [k, "text " + k] }), see = (o) => o && o.l ? o.mark + ":" + o.l[0] + o.l[1] : String(o);
const thenable = (x) => ({ x, then(yes) { junk(5); const y = this.x; Promise.resolve().then(() => { junk(5); yes(y); }); } }), later = async (x) => { junk(3); await null; junk(3); return x; };
const odd = (x) => ({ x, get then() { junk(5); return this.x.mark % 2 ? undefined : (yes) => { junk(3); yes(fresh()); }; } }), bad = (x) => ({ then(a, no) { junk(4); no(x); } });
let out = "";
for (let i = 0; i < 12; i++) {
  out += see(await thenable(fresh())) + " " + see(await later(fresh())) + " " + see((await odd(fresh())).x ?? { mark: "o", l: ["", ""] }) + " " + see(await fresh()) + "\n";
  try { await bad(fresh()); } catch (e) { out += "bad " + see(e) + "\n"; }
  const all = await Promise.all([thenable(fresh()), later(fresh()), fresh()]); out += all.map(see).join() + "\n";
}
const mine = { apply(t, l) { junk(5); return l.length + see(l[0]) + see(l[l.length - 1]) + Object.prototype.toString.call(l); } };
function hand(f) { return f.apply(this, arguments); } function two(f, a, b) { junk(1); return f.apply(null, arguments); }
for (let i = 0; i < 12; i++) out += hand(mine, fresh(), fresh()) + two(mine, fresh(), fresh()) + two((...r) => { junk(2); return r.length + see(r[2]); }, fresh(), fresh()) + "\n";
console.log(out); export { };
