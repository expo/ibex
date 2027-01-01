// What numbers and booleans have from Object.prototype, where one function gets these and objects.
var l = [true, { a: 1 }, 5, "x", false];
function show(v) { return v.toLocaleString(); }
function own(v) { return v.hasOwnProperty("a"); }
function name(v) { const f = v.hasOwnProperty; return typeof f; }
for (var i = 0; i < l.length; i++) console.log(show(l[i]), own(l[i]), name(l[i]));
const names = ["hasOwnProperty", "isPrototypeOf", "propertyIsEnumerable", "toLocaleString", "valueOf", "toString", "constructor"];
const kinds = (v) => [typeof v.hasOwnProperty, typeof v.isPrototypeOf, typeof v.propertyIsEnumerable, typeof v.toLocaleString, typeof v.valueOf, typeof v.toString, typeof v.constructor, typeof v.nothing].join();
for (const v of [1.5, true, { nothing: 1 }, "t", [1], -0, false]) console.log(kinds(v), v.toLocaleString(), v.isPrototypeOf(v), v.propertyIsEnumerable("nothing"), v.valueOf() === v);
