// A regular expression that the program writes down is only made when something needs it, and an object can have moved: what is behind a reference counts.
const tell = (what, f) => { let y; try { y = f(); } catch (e) { y = e.name + ": " + e.message; } console.log(what, y); };
const a = /b/, b = /b/g, c = /b/, d = /b/, e = /b/;
tell("fresh", () => "abc".includes(a)); tell("fresh", () => "abc".startsWith(/a/)); tell("fresh", () => "abc".endsWith(/a/));
Object.defineProperty(c, Symbol.match, { value: undefined }); d[Symbol.match] = false; e[Symbol.match] = null;
tell("undefined", () => "abc".includes(c)); tell("false", () => "/b/".includes(d)); tell("null", () => "/b/".startsWith(e)); tell("undefined", () => "abc".replaceAll(c, "x")); tell("undefined", () => [..."abc".matchAll(c)]);
delete RegExp.prototype[Symbol.match];
tell("no method", () => "abc".includes(/b/)); tell("no method", () => "abc".endsWith(b)); tell("no method", () => "abc".replaceAll(/c/, "x")); tell("no method", () => "abcb".replaceAll(/b/g, "x")); tell("no method", () => "abcb".match(/b/g)); tell("no method", () => "abcb".match("b"));
class S extends String { constructor(x) { super(x); this.more = 1; } get up() { return this.toUpperCase(); } }
const boxes = [new String("one"), new S("two"), Object("three")]; boxes[0].more = 5; boxes[1].even = { more: 6 }; Object.setPrototypeOf(boxes[2], S.prototype); Object.freeze(boxes[0]);
for (const x of boxes) { tell("box", () => String.prototype.valueOf.call(x) + String.prototype.toString.call(x) + x.at(-1) + x.length + [...x].join("-") + x.concat("!")); tell("box", () => x.up); }
tell("none", () => String.prototype.valueOf.call({})); tell("none", () => String.prototype.toString.call(/x/)); tell("none", () => String.prototype.valueOf.call(new Number(1))); tell("none", () => String.prototype.toString.call(Symbol.iterator)); tell("none", () => String.prototype.toString.call(null)); tell("proxy", () => String.prototype.valueOf.call(new Proxy(new String("x"), {})));
