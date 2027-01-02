// `eval` is there as a name, but does not compile anything.
const names = { "%eval%": eval, "%Function%": Function };
console.log(typeof eval, eval === names["%eval%"], eval.name, eval.length, eval(5), eval() === undefined);
const o = {}; console.log((0, eval)(o) === o, typeof globalThis.eval, "eval" in globalThis);
