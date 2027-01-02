// What the errors say: the getters don't name the object, and `compile` has words of its own.
const p = RegExp.prototype, say = f => { try { console.log(f()); } catch (e) { console.log(e.name + ": " + e.message); } };
for (const k of ["source", "flags", "global", "ignoreCase", "multiline", "dotAll", "unicode", "unicodeSets", "sticky", "hasIndices"]) { say(() => Object.getOwnPropertyDescriptor(p, k).get.call(null)); say(() => String(p[k])); }
say(() => Object.getOwnPropertyDescriptor(p, "source").get.call({}));
for (const k of ["match", "matchAll", "replace", "search", "split"]) say(() => p[Symbol[k]].call(1, "a"));
say(() => p.test.call({ exec() { return 1; } }, "")); say(() => /x/.compile(/a/, "g")); say(() => /x/.compile(/a/, null)); say(() => /x/.compile(/a/g, undefined).flags);
say(() => RegExp.escape(42)); say(() => Object.getPrototypeOf("".matchAll(/x/g)).next.call(null));
