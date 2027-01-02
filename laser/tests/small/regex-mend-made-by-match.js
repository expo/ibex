// The expression that `match` makes of a text is only in a variable of C (with_re in lib_string.c) while the getter for its method runs. Goes wrong in the build
// `gc` until that function holds it: `KEEP(REF(r))` behind re_new.
const old = Object.getOwnPropertyDescriptor(RegExp.prototype, Symbol.match);
Object.defineProperty(RegExp.prototype, Symbol.match, { configurable: true, get() { const l = []; for (let i = 0; i < 9; i++) l.push(["x" + i, { i }]); return function (s) { return [s, this.source, this.flags, l.length]; }; } });
console.log(String("abc".match("b+c")));
Object.defineProperty(RegExp.prototype, Symbol.match, old);
