// Errors that the interpreter makes and compiled code reads, with and without more properties.
const why = new Error("stopped"); const boxed = [why, new Error("b"), new TypeError("t")];
function pick(i) { return boxed[i] }
let stacks = 0;
for (let i = 0; i < 6; i++) { const e = pick(i % 3); if (typeof e.stack === "string" && e.stack.includes(e.message)) stacks++; console.log(e.message, e.name, Object.keys(e).length, "stack" in e, e instanceof Error, JSON.stringify(e)) }
const made = [1, 2, 3].map((x) => { const e = Reflect.construct(Error, ["r" + x]); if (x > 1) e.code = x; return e });
for (const e of made) { console.log(e.message, e.code, Object.keys(e), Object.getOwnPropertyDescriptor(e, "message").enumerable, String(e)); if (e.stack.length) stacks++ }
console.log(stacks);
// As JSON, alone and in something else, also after the stack was asked for.
const plain = new Error("j"); const more = new Error("k"); more.code = 7; const l = [plain, more];
for (let i = 0; i < 2; i++) { const e = l[i]; console.log(JSON.stringify(e), JSON.stringify({ e, i }), JSON.stringify([e])); if (e.stack.length > 0) console.log(e.message, JSON.stringify(e)) }
