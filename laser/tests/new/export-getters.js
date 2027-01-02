// What bundlers make for the exports of modules: getters that only return a variable, which can change later or not be there yet.
var __defProp = Object.defineProperty, __export = (t, all) => { for (var n in all) __defProp(t, n, { get: all[n], enumerable: true, configurable: true, set: (v) => all[n] = () => v }); };
var __esm = (fn, res) => () => (fn && (res = fn(fn = 0)), res);
var a = {}, b = {}; __export(a, { num: () => num, text: () => text, fun: () => fun, cls: () => Cls, obj: () => obj, late: () => late, flips: () => flips, fixed: () => fixed, flag: () => flag, early: () => early, none: () => none });
var num = 1.5, text = 'one', obj, late, flips = { a: 1 }, flag = true, none = null; const fixed = 42; function fun(x) { return x + 1; } class Cls { constructor(v) { this.v = v; } }
const read = (m) => [m.num, m.text, m.fun(1), new m.cls(3).v, m.obj && m.obj.k, m.late, typeof m.flips, m.fixed, m.flag, m.none].join();
let out = ''; try { a.early; } catch (e) { out += e.name + ' '; } let early = 'now'; out += a.early + ' ';
for (let i = 0; i < 60; i++) {
  if (i === 10) obj = { k: 7 }; if (i === 20) late = 'here'; if (i === 30) flips = 5; if (i === 35) flips = () => 1; if (i === 40) num = i; if (i === 45) text = null; if (i === 50) { flag = 'no'; none = [1, 2]; }
  const r = read(a); if (i % 5 === 0) out += '\n' + i + ' ' + r;
}
console.log(out);
var init_b = __esm(() => { count++; __export(b, { default: () => b_default, count: () => count }); b_default = { view: 'V' }; }), b_default, count = 0; const lazy = { get View() { return (init_b(), b).default; }, get Count() { return (init_b(), b).count; } };
let s = ''; for (let i = 0; i < 40; i++) { s = lazy.View.view + lazy.Count + i; if (i === 25) b_default = { view: 'W' }; } console.log(s, count, Object.keys(a).join(), JSON.stringify(b)); a.num = 'set'; console.log(a.num, num, { ...a }.num, Object.getOwnPropertyDescriptor(a, 'text').get());
