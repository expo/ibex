// match, search and matchAll of a text make an expression of any text. A wrong one is refused before anybody is asked to use it.
const attempt = (f) => { try { return f(); } catch (e) { return e.name + ": " + e.message; } };
for (const key of ["match", "matchAll", "search"]) {
  const was = RegExp.prototype[Symbol[key]];
  RegExp.prototype[Symbol[key]] = function (s) { return key + " of " + this.source + " in " + s; };
  for (const s of ["a", "(", "[b", "a{2,1}", "\\", "*", "(?<a>.)(?<a>.)"]) console.log(attempt(() => "text"[key](s)));
  RegExp.prototype[Symbol[key]] = was;
  console.log(attempt(() => key == "matchAll" ? [..."text".matchAll("t")].length : "text"[key]("x")), attempt(() => "text"[key]("(")));
}
