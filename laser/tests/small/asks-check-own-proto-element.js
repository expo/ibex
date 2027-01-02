// The same with `o[k] = v`.
"use strict";
function makeProtoRec(val) {
  return { a: 1, ["__proto__"]: val };
}
function setI(o, k, v) { o[k] = v; }
function getI(o, k) { return o[k]; }

const p1 = makeProtoRec({ tag: 1 });
const p2 = makeProtoRec({ tag: 2 });
delete p2["__proto__"];
const other = { a: 1, ["__proto__"]: { tag: 3 } };

for (let i = 0; i < 5; i++) {
  getI(p1, "__proto__"); getI(other, "__proto__");
  setI(p1, "__proto__", { tag: 10 + i }); setI(other, "__proto__", { tag: 20 + i });
}

const targetProto = { fromProto: "YES" };
console.log("before p2:", Object.hasOwn(p2, "__proto__"), p2.fromProto);
setI(p2, "__proto__", targetProto);
console.log("after p2:", Object.hasOwn(p2, "__proto__"), p2.fromProto, Object.getPrototypeOf(p2) === targetProto);
