// Whoever makes a getter of RegExp a plain property or the other way around gets what the standard way gives, whatever stands in it.
const P = RegExp.prototype, out = [];
const attempt = (f) => { try { return JSON.stringify(f()); } catch (e) { return e.name; } };
const uses = () => [/b/g.flags, "abcb".replace(/b/g, "-"), "abcb".match(/b/g), "abcb".search(/c/), "abcb".split(/b/), /b/.exec("abcb"), /b/y.test("b")];
const each = [() => /b/g.flags, () => "abcb".replace(/b/g, "-"), () => "abcb".match(/b/g), () => "abcb".search(/c/), () => "abcb".split(/b/), () => /b/.exec("abcb"), () => /b/y.test("b"), () => [..."abcb".matchAll(/b/g)].length];
const once = [() => "abcb".replace(/b/, "-"), () => "abcb".match(/b/), () => "abcb".search(/c/), () => /b/.test("b")];       // a getter that searches sets lastIndex back, so with g it would never end
const turned = (o, key) => {
  const d = Object.getOwnPropertyDescriptor(o, key), f = d.get || d.value;
  Object.defineProperty(o, key, d.get ? { configurable: true, value: f } : { configurable: true, get: f, set: undefined });
  console.log(String(key), (key == "exec" ? once : each).map(attempt).join(" "));
  delete o[key]; Object.defineProperty(o, key, d);
};
for (const key of ["exec", "flags", "global", "hasIndices", "ignoreCase", "multiline", "dotAll", "sticky", "unicode", "unicodeSets", "constructor", Symbol.match, Symbol.matchAll, Symbol.replace, Symbol.search, Symbol.split]) turned(P, key);
turned(RegExp, Symbol.species);
console.log("again", attempt(uses));
