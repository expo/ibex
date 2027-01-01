// An `add` of another kind counts, even if its name is the same.
const add = Set.prototype.add; Set.prototype.add = WeakSet.prototype.add; let r;
try { r = new Set([{}]).size; } catch (e) { r = e.name; } Set.prototype.add = add;
console.log(r); console.log("end");
