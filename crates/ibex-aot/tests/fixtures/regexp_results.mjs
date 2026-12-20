// The result of exec, test and replace read in every position a value can take.
const re = /(b)(c)?/, s = "abcab", out = [];
const g = () => /b/g;
const log = (...a) => out.push(a.map((v) => (v && v.index !== undefined ? v.index + ":" + [...v] : typeof v === "object" ? JSON.stringify(v) : String(v))).join(","));
const id = (x) => x;
function ret() { return re.exec(s); }
const arrow = () => re.exec(s);
function local() { const m = re.exec(s); return m; }
function assigned() { let m = 1; m = re.exec(s); return m; }
function cond() { if (re.exec(s)) return 1; return 0; }
function notCond() { if (!re.exec(s)) return 1; return 0; }
function ternary() { return re.exec(s) ? "y" : "n"; }
function and() { return re.exec(s) && 5; }
function or() { return re.exec("zz") || 6; }
function nullish() { return re.exec("zz") ?? 7; }
function optional() { return [re.exec("zz")?.index, re.exec(s)?.index]; }
function member() { return re.exec(s).index + re.exec(s)[1] + re.exec(s)["length"]; }
function arg() { return id(re.exec(s)); }
function spread() { return Math.max(...re.exec("b1".replace("1", "c")).map((x) => x.length)); }
function destruct() { const [a, b, c] = re.exec(s); const { index } = re.exec(s); return a + b + c + index; }
function literal() { return [re.exec(s), { m: re.exec(s) }.m].length + [re.exec(s)][0].index; }
function store(o) { o.m = re.exec(s); o["k"] = re.test(s); return o.m.index + String(o.k); }
function template() { return `${re.exec(s)}|${re.test(s)}|${s.replace(re, "-")}`; }
function compare() { return (re.exec(s) === null) + "" + (re.exec("zz") == null) + (re.test(s) === true); }
function type() { return typeof re.exec(s) + typeof re.exec("zz") + typeof re.test(s) + typeof s.replace(re, "-"); }
function loop() { const r = g(); let m, n = 0; while ((m = r.exec(s)) !== null) n += m.index; for (; r.exec(s); ) n += 100; do n++; while (r.test(s)); return n; }
function caught() { let m; try { m = re.exec(s); throw 0; } catch { return m; } }
function caughtLater() { let m = null; try { m = re.exec(s); out.length < 0 || null.x; } catch { } return m; }
function fin() { let m; try { return m = re.exec(s); } finally { out.push(m.index); } }
function thrown() { try { throw re.exec(s); } catch (e) { return e; } }
function captured() { let m = re.exec(s); const f = () => m; m = re.exec("xxb"); return f(); }
function overwrites() { let t = "xbx"; t = t.replace(re, "c"); t = t.replace(/c/, t); let r = re; r = r.exec(t); return t + r; }
function param(m = re.exec(s)) { return m; }
function comma() { return re.exec("zz"), re.exec(s); }
function voided() { return void re.exec(s); }
function branch(x) { let m; if (x) m = re.exec(s); else m = re.exec("xb"); return m; }
function pick(x) { let m = re.exec(s); if (x) return 1; return m; }
function later() { const m = re.exec(s); for (let i = 0; i < 3; i++) re.exec("zz"); return m; }
function sw() { switch (re.test(s)) { case true: return "t"; default: return "f"; } }
function arith() { return re.test(s) + 1 + +re.test("zz") + s.replace(re, "").length; }
function chain() { return s.replace(/a/g, "x").replace(/b/, "$&$&").split("x").length + s.replace(/a/g, "x").replace(/b/, "$&$&"); }
function nested() { return re.exec(re.exec(s)[0].replace(/c/, "")).input; }
function* gen() { const m = yield re.exec(s); yield m; return re.exec("ab"); }
async function wait() { const m = await re.exec(s); const t = re.test(s); await 0; return [m.index, t, (await s.replace(re, "!"))]; }
class C { f = re.exec(s); static g = re.test(s); get h() { return s.replace(re, "#"); } }
function unreadIndex() {
  const seen = [];
  for (const r of [/b/g, /b/y, /(b)/gy, /b/]) {
    r.lastIndex = 0; r.exec(s); seen.push(r.lastIndex); r.exec(s); seen.push(r.lastIndex); r.exec(s); seen.push(r.lastIndex);
    r.lastIndex = 1; s.replace(r, "x"); seen.push(r.lastIndex); r.lastIndex = 4; r.test(s); seen.push(r.lastIndex);
    r.lastIndex = 1; r.exec(s); s.replace(r, "$1"); seen.push(r.lastIndex);
  }
  return seen.join(" ");
}
class Own { test(x) { return "own " + x; } exec(x) { return [x]; } replace(a, b) { return a + b; } }
function ownMethods() { const o = new Own(); return o.test(1) + o.exec(2)[0] + o.replace(3, 4); }
function all() {
  for (const f of [ret, arrow, local, assigned, cond, notCond, ternary, and, or, nullish, optional, member, arg, spread, destruct, literal,
    template, compare, type, loop, caught, caughtLater, fin, thrown, captured, overwrites, param, comma, voided, later, sw, arith, chain, nested, unreadIndex, ownMethods]) log(f.name, f());
  log(store({}), branch(1), branch(0), pick(1), pick(0));
  const it = gen(); log(it.next().value, it.next(8).value, it.next().value);
  const c = new C(); log(c.f, C.g, c.h);
}
for (let i = 0; i < 3; i++) all();
let kept = re.exec(s); re.exec("zz"); log(kept);
wait().then((v) => { log(...v); console.log(out.join("\n")); });
