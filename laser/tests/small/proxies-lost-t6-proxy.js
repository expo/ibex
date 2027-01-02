// __lookupGetter__ and for-in ask a prototype that a trap has just made for a property and then for its prototype: during the first trap nobody holds it
const churn = () => { const l = []; for (let i = 0; i < 40; i++) l.push({ i, t: "junk".repeat(12) + i, u: [i, i + 1, i + 2, i + 3] }); return l.length; };
const alone = (f) => { churn(); const x = f(); churn(); return x; };      // with nothing but rubbish around it
const last = { get a() { return "found"; } }, target = {};
const own = { getOwnPropertyDescriptor() { churn(); return undefined; }, getPrototypeOf() { return last; } };
const p = new Proxy({}, { getPrototypeOf: () => alone(() => new Proxy(target, own)) });
console.log(typeof p.__lookupGetter__("a"));
