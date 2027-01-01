// A built-in method that an object of the program has as its own is called on that object, and not on an array.
const show = (...a) => console.log(...a.map((x) => typeof x === "string" ? x : JSON.stringify(x)));
function cut(x) { return x.slice(1); }
function add(x, y) { return x.push(y); }
function glue(x) { return x.join("-"); }
function at(x, i) { return x.charCodeAt(i); }
const lit = { length: 3, 0: "a", 1: "b", 2: "c", slice: Array.prototype.slice, push: Array.prototype.push, join: Array.prototype.join };
for (let i = 0; i < 300; i++) { cut([i, 2, 3]); add([i], 1); glue([i, 2]); }
show(cut([1, 2, 3]), cut(lit), add([1], 2), add(lit, "d"), lit.length, lit[3], glue([1, 2]), glue(lit));
class List { constructor(...a) { this.length = a.length; for (let i = 0; i < a.length; i++) this[i] = a[i]; } }
List.prototype.slice = Array.prototype.slice;
List.prototype.join = Array.prototype.join;
show(cut(new List(5, 6, 7)), glue(new List(5, 6, 7)));
const few = { length: 2, slice: Array.prototype.slice, join: Array.prototype.join };
show(cut(few), glue(few));
const word = { toString() { return "xyz"; }, charCodeAt: String.prototype.charCodeAt, slice: String.prototype.slice };
for (let i = 0; i < 300; i++) at("abc" + i, 1);
show(at("abc", 1), at(word, 1), cut(word), cut("hello"));
// The same in objects used as dictionaries, with values of several kinds.
const made = {};
for (const k of ["a", "b", "c", "slice", "join"]) made[k + ""] = k === "a" ? 1 : k === "b" ? "two" : k === "c" ? [3] : Array.prototype[k];
made["length"] = 2; made["x" + 1] = true;
show(cut(made), glue(made));
const bag = Object.assign({}, { size: 4, has: Set.prototype.has, get: Map.prototype.get });
function has(s, v) { return s.has(v); }
for (let i = 0; i < 300; i++) has(new Set([i]), i);
try { show(has(bag, 1)); } catch (e) { show(e.constructor.name); }
function own(o, k) { return o.hasOwnProperty(k); }
for (let i = 0; i < 300; i++) own({ a: i }, "a");
show(own(made, "a"), own({ hasOwnProperty: () => 7 }, "a"), own({ hasOwnProperty: Object.prototype.isPrototypeOf }, "a"));
