// String.prototype.match / search / matchAll with an invalid literal pattern skip validation in re_new because src and flags are < gc.low.
const origMatch = RegExp.prototype[Symbol.match];
RegExp.prototype[Symbol.match] = function () { return "WRONG:" + this.source; };
try {
  console.log("match:", "a".match("("));
} catch (e) {
  console.log("match:", e.name);
}
RegExp.prototype[Symbol.match] = origMatch;

const origSearch = RegExp.prototype[Symbol.search];
RegExp.prototype[Symbol.search] = function () { return 999; };
try {
  console.log("search:", "a".search("["));
} catch (e) {
  console.log("search:", e.name);
}
RegExp.prototype[Symbol.search] = origSearch;

const origExec = RegExp.prototype.exec;
RegExp.prototype.exec = () => null;
try {
  console.log("match exec:", "a".match("("));
} catch (e) {
  console.log("match exec:", e.name);
}
RegExp.prototype.exec = origExec;
