// the same with for-in
const churn = () => { const l = []; for (let i = 0; i < 40; i++) l.push({ i, t: "junk".repeat(12) + i, u: [i, i + 1, i + 2, i + 3] }); return l.length; };
const alone = (f) => { churn(); const x = f(); churn(); return x; };      // with nothing but rubbish around it
const last = { a: 1 }, target = {};
const own = { getOwnPropertyDescriptor() { churn(); return undefined; }, getPrototypeOf() { return last; } };
const p = new Proxy({}, { ownKeys: () => ["a"], getOwnPropertyDescriptor: () => undefined, getPrototypeOf: () => alone(() => new Proxy(target, own)) });
let l = "in"; for (const x in p) l += " " + x;
console.log(l);
