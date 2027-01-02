// the first line of `stack`: nobody holds the name while the getter of the message runs
const churn = () => { const l = []; for (let i = 0; i < 40; i++) l.push({ i, t: "junk".repeat(12) + i, u: [i, i + 1, i + 2, i + 3] }); return l.length; };
const alone = (f) => { churn(); const x = f(); churn(); return x; };      // with nothing but rubbish around it
class E extends Error { get name() { return alone(() => "name".repeat(12) + churn()); } get message() { churn(); return "text"; } }
const e = new E();
console.log(e.stack.split("\n")[0]);
