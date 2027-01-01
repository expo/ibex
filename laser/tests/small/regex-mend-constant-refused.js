// A text of the program isn't an expression that the compiler has looked at: `match` has to refuse it before it asks for Symbol.match.
for (const k of ["match", "search", "matchAll"]) {
  const s = Symbol[k], old = Object.getOwnPropertyDescriptor(RegExp.prototype, s); let asked = 0;
  Object.defineProperty(RegExp.prototype, s, { configurable: true, get() { asked++; return old.value; } });
  try { "abc"[k]("("); } catch (e) { console.log(e.name, asked); }
  Object.defineProperty(RegExp.prototype, s, old);
}
