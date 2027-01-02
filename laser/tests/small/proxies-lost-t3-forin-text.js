// The names of a text are listed, and then the proxy above String.prototype is asked for its own, which collects
const junk = () => { const l = []; for (let i = 0; i < 3000; i++) l.push([i], { i, s: "x" + i }, "junk" + i, () => i); return l; };
Object.setPrototypeOf(String.prototype, new Proxy({}, { ownKeys() { junk(); return []; } }));
const names = () => { const l = []; for (const k in "abcdefghij".repeat(3)) l.push(k); return l.join(); };
console.log(names());
