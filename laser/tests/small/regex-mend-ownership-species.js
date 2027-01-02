// A constructor that a getter has just made, with a getter for Symbol.species: nobody else has it while that runs.
const said = [], litter = () => { const l = []; for (let i = 0; i < 9; i++) l.push(["x" + i, { i }]); return l.length; };
const like = () => { const tag = "t" + litter(); return { flags: "g", lastIndex: 0, get constructor() { const own = tag + litter(); return { get [Symbol.species]() { litter(); return function (_, flags) { litter(); said.push(own + flags); return { lastIndex: 0, exec() { return null; } }; }; } }; } }; };
for (let i = 0; i < 3; i++) { RegExp.prototype[Symbol.split].call(like(), "ab" + i); [...RegExp.prototype[Symbol.matchAll].call(like(), "ab" + i)]; }
console.log(said.join());
