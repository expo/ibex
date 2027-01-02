// The arguments object as the description of a property. Every object has `writable` meanwhile.
const o = {}; Object.prototype.writable = true; const a = (function () { return arguments })();
Object.defineProperty(o, "p", a); const was = o.hasOwnProperty("p"); o.p = "w"; const p = o.p; delete Object.prototype.writable; console.log(was, p, "writable" in o);
