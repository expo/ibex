// Functions used as classes, with getters and setters on their prototypes.
var Parser = function Parser(text) { this.text = text; this.pos = 0; this.stack = []; this.seen = 0; };
var acc = { rest: { configurable: true }, depth: { configurable: true }, mark: { configurable: true } };
acc.rest.get = function () { return this.text.slice(this.pos); };
acc.depth.get = function () { return this.top().n; };
acc.mark.get = function () { return this.seen; };
acc.mark.set = function (v) { this.seen = v * 2; };
Parser.prototype.top = function () { return this.stack[this.stack.length - 1]; };
Parser.prototype.next = function () { this.pos++; this.stack.push({ n: this.pos }); return this.text.charCodeAt(this.pos - 1); };
Object.defineProperties(Parser.prototype, acc);
Parser.parse = function (text) { return new this(text).run(); };
Parser.prototype.run = function () { let t = 0; while (this.pos < this.text.length) { t += this.next() + this.depth + this.rest.length; this.mark = t & 7; t += this.mark; } return t; };
function Sub(text) { Parser.call(this, text); this.more = 1; } Sub.prototype = Object.create(Parser.prototype); Sub.prototype.constructor = Sub; Sub.prototype.twice = function () { return this.run() * 2 + this.mark; };
let t = 0; for (let k = 0; k < 500; k++) t += Parser.parse("some text " + k) + new Sub("abc" + k).twice(); console.log(t);
const p = new Parser("xyz"); p.next(); console.log(p.rest, p.depth, "rest" in p, Object.keys(p).join(), p.hasOwnProperty("rest"), JSON.stringify(p));
try { (function () { "use strict"; p.rest = 5; })(); } catch (e) { console.log(e instanceof TypeError); } console.log(p.rest);
Object.defineProperty(Parser.prototype, "rest", { get() { return "changed"; }, configurable: true }); console.log(p.rest, new Sub("q").rest);
Object.defineProperty(p, "depth", { value: 99 }); console.log(p.depth, Parser.parse("ab"));
Object.defineProperty(Parser.prototype, "mark", { value: 3, writable: true }); console.log(p.mark, Parser.parse("ab"), new Sub("ab").twice());
