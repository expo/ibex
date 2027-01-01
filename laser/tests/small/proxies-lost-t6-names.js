// for-in over a text: nobody holds the list of its places while a proxy behind String.prototype is asked for its keys
const churn = () => { const l = []; for (let i = 0; i < 40; i++) l.push({ i, t: "junk".repeat(12) + i, u: [i, i + 1, i + 2, i + 3] }); return l.length; };
const alone = (f) => { churn(); const x = f(); churn(); return x; };      // with nothing but rubbish around it
Object.setPrototypeOf(String.prototype, new Proxy({}, { ownKeys() { churn(); return []; } }));
const text = "abcdefghijklmnopqrstuvw"; let l = "in";
churn(); for (const x in text) l += " " + x;
console.log(l);
