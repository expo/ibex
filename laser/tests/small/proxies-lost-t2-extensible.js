// The answer of a trap for `isExtensible` that only the engine has, while it asks the target, which is a proxy too
let n = 0, last;
const churn = () => { [3, 1, 2].sort((a, b) => { last = [a]; return a - b; }); return JSON.parse(MUCH); };
const MUCH = JSON.stringify(Array.from({ length: 3000 }, (_, i) => ({ i, s: "junk" + i, l: [i, "x" + i] })));
const target = new Proxy(Object.preventExtensions({}), { isExtensible() { churn(); return false; } });
const p = new Proxy(target, { isExtensible() { const l = []; for (let i = 0; i < 40; i++) l.push({ i }); const no = BigInt(n) - BigInt(n); for (let i = 0; i < 40; i++) l.push({ i }); return no; } });
for (let i = 0; i < 3; i++) try { console.log(Object.isExtensible(p)); } catch (e) { console.log(e.message); }
