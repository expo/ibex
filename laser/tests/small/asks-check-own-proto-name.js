// An own property with the name `__proto__`, deleted and then set by name: that sets the prototype.
"use strict";
function makeProtoRec(val) {
  return { a: 1, ["__proto__"]: val };
}
function setP(o, v) { o.__proto__ = v; }
function getP(o) { return o.__proto__; }

const p1 = makeProtoRec({ tag: 1 });
const p2 = makeProtoRec({ tag: 2 });
delete p2["__proto__"];
const other = { a: 1, ["__proto__"]: { tag: 3 } };

for (let i = 0; i < 5; i++) {
  getP(p1); getP(other);
  setP(p1, { tag: 10 + i }); setP(other, { tag: 20 + i });
}

const targetProto = { fromProto: "YES" };
console.log("before p2:", Object.hasOwn(p2, "__proto__"), p2.fromProto);
setP(p2, targetProto);
console.log("after p2:", Object.hasOwn(p2, "__proto__"), p2.fromProto, Object.getPrototypeOf(p2) === targetProto);
