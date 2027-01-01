// Once a spread has thrown, nothing that comes after it is looked at any more
const log = []; const thrower = (name, how) => { const a = [1, 2]; Object.defineProperty(a, Symbol.iterator, { get() { log.push(name); if (how === "get") throw name; return function () { log.push(name + " called"); if (how === "call") throw name; return { next() { log.push(name + " next"); throw name; }, return() { log.push(name + " return"); return {}; } }; }; } }); return a; };
const note = (x) => { log.push("arg " + x); return x; }; function f() { log.push("ran"); return arguments.length; } class C { constructor(...l) { log.push("made"); this.n = l.length; } } const o = { m: f };
const holes = [...Array(60).keys()]; delete holes[41]; delete holes[43]; const holes_ = 0, show = (n, g) => { log.length = 0; let r; try { r = String(g()); } catch (e) { r = "threw " + (e instanceof TypeError ? "TypeError" : String(e && e.message || e)); } console.log(n, r, log.join()); };
for (const how of ["get", "call", "next"]) for (let r = 0; r < 3; r++) {
  const a = thrower("a", how), b = thrower("b", how), g = [1, 2];
  show("call " + how, () => f(...a, ...b)); show("eight", () => f(...a, ...a, ...a, ...a, ...a, ...a, ...a, ...a)); show("after good", () => f(...g, ...a, ...g, ...b)); show("method", () => o.m(0, ...a, ...b)); show("new", () => new C(...a, ...b).n); show("array", () => [...a, ...b].length);
  show("args", () => f(note(1), ...a, note(2))); show("array args", () => [note(1), ...a, note(2)].length); show("null", () => f(...null, ...a)); show("array null", () => [...undefined, ...a].length); show("null last", () => f(...a, ...null)); show("optional", () => o.x?.(...a, ...b)); show("math", () => Math.max(...a, ...b)); show("apply", () => Reflect.construct(C, [...a, ...b]).n);
}
let asked = 0; Object.defineProperty(Array.prototype, 41, { get() { asked++; log.push("hole 1"); throw "hole"; }, configurable: true }); Object.defineProperty(Array.prototype, 43, { get() { asked++; log.push("hole 3"); return 4; }, configurable: true });
for (let r = 0; r < 3; r++) { show("holes", () => f(...holes, ...holes)); show("holes new", () => new C(...holes, ...holes).n); show("holes array", () => [...holes, ...holes].length); show("holes one", () => f(...holes)); }
delete Array.prototype[41]; delete Array.prototype[43]; console.log(asked, f(...holes, ...holes), [...holes].length);
