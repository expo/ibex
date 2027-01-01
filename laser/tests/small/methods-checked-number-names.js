class A { b = 1; "2" = 2; a = 3; "0" = 4; }
const o = { b: 1, 2: 2, a: 3, 0: 4 }; const s = new A();
for (const x of [s, o]) { console.log(Object.keys(x).join(), JSON.stringify(x), Object.entries(x).join("|"), Object.keys({ ...x }).join()); const l = []; for (const k in x) l.push(k); console.log(l.join(), Object.getOwnPropertyNames(x).join(), Object.keys(Object.assign({}, x)).join(), x); }
console.log(Object.keys(structuredClone(s)).join());
