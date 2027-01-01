// The same when working out the names does something.
var counter = 0; var l = []; var key1 = { toString: function () { l.push(counter); counter += 1; return "b" } };
class C { a() { return "A" } [key1]() { return "B" } c() { return "C" } }
console.log(counter, new C().a(), new C().b()); console.log(Object.keys(C.prototype).length, Object.getOwnPropertyNames(C.prototype).join());
