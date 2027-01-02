// Symbol.iterator is read once
let log = [];
const o = { get [Symbol.iterator]() { log.push("get"); return function* () { yield 1; yield 2; }; } };
console.log(Array.from(o).join(), log.length); log = [];
console.log(Array.from(o, x => x * 2).join(), log.length); log = [];
class A extends Array {} console.log(A.from(o).join(), log.length);
console.log("end");
