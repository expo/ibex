// fresh keys that need several calls to become a name
let junk = []; const fill = () => { for (let i = 0; i < 50; i++) junk[i] = { i, v: "z" + i }; };
const key = n => ({ get [Symbol.toPrimitive]() { fill(); return undefined; }, get toString() { fill(); return () => { fill(); return {}; }; }, valueOf() { fill(); return "k" + this.n; }, n });
const e = n => ({ get 0() { return key(n); }, get 1() { fill(); return { n }; } });
const o = Object.fromEntries([e(1), e(2)]);
console.log(Object.keys(o).join(), o.k1.n, o.k2.n);
const g = Object.groupBy([1, 2, 3], x => key(x % 2));
console.log(Object.keys(g).join(), g.k1.join()); console.log("end");
