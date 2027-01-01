// __lookupGetter__ makes a key of its argument, and nobody holds that while a trap says what the prototype is
const churn = () => { const l = []; for (let i = 0; i < 40; i++) l.push({ i, t: "junk".repeat(12) + i, u: [i, i + 1, i + 2, i + 3] }); return l.length; };
const alone = (f) => { churn(); const x = f(); churn(); return x; };      // with nothing but rubbish around it
const name = () => "name".repeat(12) + churn();
const p = new Proxy({}, { getPrototypeOf() { churn(); return Object.defineProperty({}, name(), { get() { return 1; } }); } });
console.log(typeof p.__lookupGetter__({ toString: () => alone(name) }));
