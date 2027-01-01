// Regular expressions that are written in the program and get properties of their own, or another prototype.
const kind = f => { try { const y = f(); return typeof y === "function" ? "function" : String(y) } catch (e) { return e.constructor.name } }, show = (...l) => console.log(l.map(f => kind(f)).join(" "));
const a = /a/; show(() => a.test("a"), () => a.other, () => a.exec("a").index); a.exec = 5; a.other = 6; show(() => a.exec, () => typeof a.exec, () => a.other, () => a.test("a"), () => Object.keys(a).join());
const b = /b/, t = r => r.test("b"), e = r => typeof r.exec; for (let i = 0; i < 20; i++) t(/b/); b.test = () => "own"; show(() => t(/b/), () => t(b), () => t(/x/), () => e(b)); delete b.test; show(() => t(b));
const c = /c/; Object.setPrototypeOf(c, { test: () => "other" }); show(() => c.test("c"), () => c.exec, () => c.source, () => t(/b/));
const d = /d/g; d.exec = function (s) { return RegExp.prototype.exec.call(this, s.toLowerCase()) }; show(() => d.test("XD"), () => "XDD".replace(d, "."), () => "XD".search(d), () => d.lastIndex);
const f = /f/; Object.defineProperty(f, "flags", { value: "g" }); Object.defineProperty(f, "test", { get() { return () => "got" } }); show(() => f.flags, () => f.test("f")); const g = Object.freeze(/g/); show(() => g.test("g"), () => g.lastIndex, () => { "use strict"; g.x = 1; return g.x });
