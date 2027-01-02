// y/s/iter.lsr:768 (`shut`):
// `shut` skips calling `return` on a K_IT iterator when `it.pos == NONE`, even if the loop itself
// has not observed `done: true` and the iterator was exhausted externally inside the loop body.
const mapProto = Object.getPrototypeOf(new Map().entries());
const m = new Map([["a", 1], ["b", 2]]);
const it = m.entries();
let called = 0;
for (const [k, v] of it) {
  it.next();
  it.next();
  mapProto.return = function() { called++; return { done: true }; };
  break;
}
delete mapProto.return;
console.log("called:", called);
console.log("done");
