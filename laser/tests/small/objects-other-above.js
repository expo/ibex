// An empty place of a list shows what Array.prototype or Object.prototype has there, however it came there.
"use strict";
const l = [, 1], at = (o, i) => o[i]; let t = "";
const look = n => { t += at(l, 0) + "," + at(l, 5) + "," + at([], 0) + "," + at([1.5, , 2], 1) + "," + (0 in l); console.log(n + " " + t); t = ""; };
for (let i = 0; i < 3; i++) look("nothing yet");
Array.prototype.push("pushed"); look("push"); Array.prototype.length = 0; look("length");
Array.prototype[5] = "five"; look("index"); delete Array.prototype[5]; look("deleted");
Object.prototype[1] = "object"; look("object"); delete Object.prototype[1]; look("deleted");
Array.prototype.splice(0, 0, "a", "b"); look("splice"); Array.prototype.length = 0;
Array.prototype.unshift("u"); look("unshift"); Array.prototype.shift(); look("shift");
Object.defineProperty(Array.prototype, 0, { get() { return "got"; }, set(x) { t += "set " + x + " "; }, configurable: true }); look("getter");
{ const a = []; a[0] = 7; a[1] = 8; look(Object.keys(a).join() + a.length); } delete Array.prototype[0];
Object.defineProperty(Object.prototype, 3, { value: 1, writable: false, configurable: true });
{ const a = [1, 2]; let e = ""; try { a[3] = 7; } catch (x) { e = x.name; } look(e + Object.keys(a).join() + a.length); } delete Object.prototype[3];
Array.prototype.fill.call(Array.prototype, 1); Reflect.set(Array.prototype, 1, "r"); look("Reflect"); Array.prototype.length = 0;
Object.assign(Array.prototype, ["assigned"]); look("assign"); Array.prototype.pop(); look("pop");
Array.prototype.copyWithin.call(Array.prototype, 0, 0); Array.prototype.concat(1); look("last");
