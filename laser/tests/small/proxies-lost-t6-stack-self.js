// the first line of `stack`: compiled, nobody holds the error itself while its getters run
const churn = () => { const l = []; for (let i = 0; i < 40; i++) l.push({ i, t: "junk".repeat(12) + i, u: [i, i + 1, i + 2, i + 3] }); return l.length; };
const alone = (f) => { churn(); const x = f(); churn(); return x; };      // with nothing but rubbish around it
class E extends Error { get message() { churn(); return "text"; } }
console.log(new E().stack.split("\n")[0]);
