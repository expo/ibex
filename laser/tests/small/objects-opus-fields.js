// fields of classes that lie on what already has something under that name
const tried = f => { try { return f(); } catch (e) { return e.name + ": " + e.message; } };
const say = (what, x) => console.log(what, JSON.stringify(x));
class E extends Error { stack = 1; message = "own"; }
const e = new E("first");
say("error", [e.stack, e.message, Object.keys(e), Reflect.ownKeys(e)]);
delete e.stack;
say("without", [e.stack === undefined, "stack" in e, Object.keys(e)]);
say("text 0", tried(() => { class X extends String { 0 = "x"; } return Reflect.ownKeys(new X("abc")); }));
say("text length", tried(() => { class X extends String { length = 7; } return new X("abc").length; }));
say("text 3", tried(() => { class X extends String { 3 = "x"; } const x = new X("abc"); return [Reflect.ownKeys(x), x[3]]; }));
say("list", tried(() => { class X extends Array { 0 = "x"; } const x = new X(3); return [x.length, x[0], Object.keys(x)]; }));
say("list length", tried(() => { class X extends Array { length = 2; } return new X(3).length; }));
say("typed", tried(() => { class X extends Uint8Array { 0 = 300; } return new X(2)[0]; }));
say("typed 5", tried(() => { class X extends Uint8Array { 5 = 1; } return new X(2)[5]; }));
say("typed -0", tried(() => { class X extends Uint8Array { "-0" = 1; } return new X(2)["-0"]; }));
say("regexp", tried(() => { class X extends RegExp { lastIndex = 2; } return new X("a", "g").lastIndex; }));
say("map", tried(() => { class X extends Map { size = 9; } return new X([[1, 2]]).size; }));
class Back { constructor(x) { return x; } }
say("function", tried(() => { class X extends Back { name = "n"; length = 7; } const x = new X(function f(a, b) { return 1; }); return [x.name, x.length, x(), Object.keys(x)]; }));
say("function prototype", tried(() => { class X extends Back { prototype = 5; } return new X(function f() {}).prototype; }));
say("arrow prototype", tried(() => { class X extends Back { prototype = 5; } return new X(() => 1).prototype; }));
say("class", tried(() => { class X extends Back { name = "n"; s = 2; } const x = new X(class Y { static s = 1; }); return [x.name, x.s, Reflect.ownKeys(x)]; }));
say("built in", tried(() => { class X extends Back { length = 5; } const x = new X((0, Math.max).bind(null, 1)); return [x.length, x(3)]; }));
say("date", tried(() => { class X extends Date { a = 5; } const x = new X(0); return [x.a, x.getTime(), Object.keys(x)]; }));
say("arguments", tried(() => { class X extends Back { 0 = "x"; length = 9; } return (function () { const x = new X(arguments); return [x[0], x.length, Object.keys(x)]; })(1, 2); }));
say("boxed number", tried(() => { class X extends Number { a = 1; } const x = new X(5); return [x.a, +x, Object.keys(x)]; }));
say("closed", tried(() => { class X extends Back { a = 1; } return new X(Object.preventExtensions({})); }));
say("fixed", tried(() => { class X extends Back { a = 1; } return new X(Object.freeze({ a: 2 })); }));
say("getter", tried(() => { class X extends Back { a = 1; } return new X({ get a() { return 5; } }); }));
say("getter that stays", tried(() => { class X extends Back { a = 1; } return new X(Object.defineProperty({}, "a", { get() { return 5; } })); }));
say("proxy", tried(() => { const seen = []; class X extends Back { a = 1; } new X(new Proxy({}, { defineProperty(t, k, d) { seen.push(k, d); return Reflect.defineProperty(t, k, d); } })); return seen; }));
say("proxy says no", tried(() => { class X extends Back { a = 1; } return new X(new Proxy({}, { defineProperty() { return false; } })); }));
