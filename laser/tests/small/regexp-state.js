// What a regular expression remembers, and programs that change what is built in.
const G = /a+/g, Y = /b/y, P = /c/, U = /\u{1F600}/gu;
function step(re, s, at) { re.lastIndex = at; const hit = re.test(s); return hit + ":" + re.lastIndex; }
const out = [];
for (let i = 0; i < 40; i++) out.push(step(G, "xaaybaab", i % 10), step(Y, "abba", i % 5), step(P, "abcabc", i % 7), step(U, "x\u{1F600}y\u{1F600}", i % 7));
console.log(out.slice(0, 60).join(" "));
function odd(re, v) { re.lastIndex = v; const a = re.lastIndex; const b = re.test("aaaa"); return `${typeof a} ${b} ${re.lastIndex}`; }
console.log(odd(G, "2"), odd(G, 1.7), odd(G, -3), odd(G, NaN), odd(G, null), odd(G, undefined), odd(G, { valueOf() { return 3; } }), odd(G, 99));
for (const x of [5, null, undefined, true, { toString: () => "xa" }]) { G.lastIndex = 0; console.log(G.test(x), /u/.test(x)); }
const F = Object.freeze(/a/g); try { "use strict"; F.test("a"); console.log("no error"); } catch (e) { console.log(e.name); }
console.log(F.lastIndex);
class Mine extends RegExp { exec(s) { out.length = 0; return super.exec(s); } }
const M = new Mine("a", "g"); console.log(M.test("ba"), M.lastIndex, out.length);
const K = /k/g; K.exec = () => null; console.log(K.test("k"), K.lastIndex);
let count = 0; for (let i = 0; i < 3000; i++) { G.lastIndex = i % 3; if (G.test("aab" + i)) count += G.lastIndex; } console.log(count);
const old = RegExp.prototype.exec; RegExp.prototype.exec = function (s) { count++; return old.call(this, s); };
console.log(P.test("c"), G.test("a"), count); RegExp.prototype.exec = old; console.log(P.test("c"), count);
