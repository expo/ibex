"use strict";
function makeConst() {
  const a = [];
  for (let i = 0; i < 5; i++) a.push(1);
  return a;
}
const a = makeConst();
console.log(a.length, Object.keys(a).join(","), Reflect.ownKeys(a).join(","));
