// a getter that is a proxy without a trap: looking for `apply` takes the getter out of the object, and nobody holds the target while it runs
const churn = () => { const l = []; for (let i = 0; i < 40; i++) l.push({ i, t: "junk".repeat(12) + i, u: [i, i + 1, i + 2, i + 3] }); return l.length; };
const alone = (f) => { churn(); const x = f(); churn(); return x; };      // with nothing but rubbish around it
const o = {};
const away = { get apply() { Object.defineProperty(o, "x", { value: 1 }); return undefined; } };
const make = (text) => alone(() => function () { churn(); return (() => text)(); });
(() => { Object.defineProperty(o, "x", { configurable: true, get: new Proxy(make("text".repeat(20) + o), away) }); })();
console.log(o.x);
