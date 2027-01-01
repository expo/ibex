// A call that, as far as the training run knows, never comes back: it always ended in an exception there
function walk(t, e) { if (t === 7) throw new Error("seven"); if (typeof t === "object" && t) for (const k in t) k !== "up" && walk(t[k], e); return t; }
const tree = { a: { b: 1, c: { d: 2 } }, e: undefined, f: true, g: null, h: "text" };
for (let i = 0; i < 200; i++) walk(tree, i);
console.log(JSON.stringify(walk(tree, 1)));
try { walk({ x: { y: 7 } }, 1); } catch (e) { console.log(e.message); }
console.log(walk(undefined, 1), walk(false, 1), walk(3, 1));
