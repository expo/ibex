// the class behind super() is a proxy without a trap: looking for `construct` takes it away, and nobody holds the target while it runs
const churn = () => { const l = []; for (let i = 0; i < 40; i++) l.push({ i, t: "junk".repeat(12) + i, u: [i, i + 1, i + 2, i + 3] }); return l.length; };
const alone = (f) => { churn(); const x = f(); churn(); return x; };      // with nothing but rubbish around it
let D;
const away = { get construct() { Object.setPrototypeOf(D, Object); return undefined; } };
const make = (text) => { const f = alone(() => function () { churn(); this.t = (() => text)(); }); f.prototype = { p: 1 }; return f; };
(() => { D = class extends new Proxy(make("text".repeat(20) + churn()), away) { constructor() { super(); this.d = 1; } }; })();
churn();
console.log(new D().t);
